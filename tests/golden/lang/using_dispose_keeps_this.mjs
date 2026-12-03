// Node twin of using_dispose_keeps_this.velt: tsc's output (ES2022, `using` lowered by its helpers),
// which prints using_dispose_keeps_this.out on Node 22.
"use strict";
var __addDisposableResource = (this && this.__addDisposableResource) || function (env, value, async) {
    if (value !== null && value !== void 0) {
        if (typeof value !== "object" && typeof value !== "function") throw new TypeError("Object expected.");
        var dispose, inner;
        if (async) {
            if (!Symbol.asyncDispose) throw new TypeError("Symbol.asyncDispose is not defined.");
            dispose = value[Symbol.asyncDispose];
        }
        if (dispose === void 0) {
            if (!Symbol.dispose) throw new TypeError("Symbol.dispose is not defined.");
            dispose = value[Symbol.dispose];
            if (async) inner = dispose;
        }
        if (typeof dispose !== "function") throw new TypeError("Object not disposable.");
        if (inner) dispose = function() { try { inner.call(this); } catch (e) { return Promise.reject(e); } };
        env.stack.push({ value: value, dispose: dispose, async: async });
    }
    else if (async) {
        env.stack.push({ async: true });
    }
    return value;
};
var __disposeResources = (this && this.__disposeResources) || (function (SuppressedError) {
    return function (env) {
        function fail(e) {
            env.error = env.hasError ? new SuppressedError(e, env.error, "An error was suppressed during disposal.") : e;
            env.hasError = true;
        }
        var r, s = 0;
        function next() {
            while (r = env.stack.pop()) {
                try {
                    if (!r.async && s === 1) return s = 0, env.stack.push(r), Promise.resolve().then(next);
                    if (r.dispose) {
                        var result = r.dispose.call(r.value);
                        if (r.async) return s |= 2, Promise.resolve(result).then(next, function(e) { fail(e); return next(); });
                    }
                    else s |= 1;
                }
                catch (e) {
                    fail(e);
                }
            }
            if (s === 1) return env.hasError ? Promise.reject(env.error) : Promise.resolve();
            if (env.hasError) throw env.error;
        }
        return next();
    };
})(typeof SuppressedError === "function" ? SuppressedError : function (error, suppressed, message) {
    var e = new Error(message);
    return e.name = "SuppressedError", e.error = error, e.suppressed = suppressed, e;
});
// check: no leaks
// A `[Symbol.dispose]()` hook that keeps `this` (stores it, or only on some paths): `using` runs it
// once, while the object still has its reference, and the object lives on where the hook put it.
// Its last drop later frees it without running the hook again, as Node runs it once per `using`
// (velt_vir glue/dispose_keeps.rs, #4085 item 3).
let held = null;
let calls = 0;
class Res {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        calls++;
        console.log(`dispose ${this.id} call ${calls}`);
        held = this;
    }
}
function once() {
    const env_1 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_1, new Res(1), false);
        console.log("body");
    }
    catch (e_1) {
        env_1.error = e_1;
        env_1.hasError = true;
    }
    finally {
        __disposeResources(env_1);
    }
}
const odd = [];
class Conn {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`dispose ${this.id}`);
        if (this.id % 2 == 1)
            odd.push(this);
    }
}
function work(i) {
    const env_2 = { stack: [], error: void 0, hasError: false };
    try {
        const c = __addDisposableResource(env_2, new Conn(i), false);
        console.log(`work ${c.id}`);
    }
    catch (e_2) {
        env_2.error = e_2;
        env_2.hasError = true;
    }
    finally {
        __disposeResources(env_2);
    }
}
const kept = [];
let runs = 0;
class Base {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        runs++;
        if (this.id % 3 == 0)
            kept.push(this);
    }
}
class Sub extends Base {
    tag;
    constructor(id, tag) {
        super(id);
        this.tag = tag;
    }
    describe() {
        return `${this.tag}${this.id}`;
    }
}
function use(i) {
    const env_3 = { stack: [], error: void 0, hasError: false };
    try {
        const b = __addDisposableResource(env_3, i % 2 == 0 ? new Sub(i, "s") : new Base(i), false);
        console.log(`use ${b.id}`);
    }
    catch (e_3) {
        env_3.error = e_3;
        env_3.hasError = true;
    }
    finally {
        __disposeResources(env_3);
    }
}
function main() {
    once();
    console.log(`held ${held.id}`);
    held = null;
    console.log(`calls ${calls}`);
    for (let i = 1; i <= 4; i++)
        work(i);
    console.log(`odd ${odd.map((k) => k.id).join(",")}`);
    odd.length = 0;
    for (let i = 1; i <= 6; i++)
        use(i);
    console.log(`kept ${kept.map((k) => k.id).join(",")} runs ${runs}`);
    for (const k of kept)
        console.log(k instanceof Sub ? k.describe() : `base${k.id}`);
    kept.length = 0;
    let n = 0;
    for (let i = 0; i < 1000; i++) {
        const env_4 = { stack: [], error: void 0, hasError: false };
        try {
            const b = __addDisposableResource(env_4, new Base(i * 2 + 1), false);
            n += b.id;
        }
        catch (e_4) {
            env_4.error = e_4;
            env_4.hasError = true;
        }
        finally {
            __disposeResources(env_4);
        }
    }
    console.log(n, runs, kept.length);
    kept.length = 0;
    console.log(`runs ${runs}`);
}
main();
