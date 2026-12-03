// Node twin of using_dispose_keeps_this_calls.velt: tsc's output (ES2022, `using` lowered by its helpers),
// which prints using_dispose_keeps_this_calls.out on Node 22.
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
// A `[Symbol.dispose]()` hook that keeps `this` through a call it makes: an overridden method
// (`this.enroll()`), an interface's method, a function value (`keeper(this)`), another object's
// overridden method (`sink.take(this)`), or through a closure it makes over `this`, also one
// that only a nested closure uses (`() => { const g = () => pool2.push(this); … }`). `using` runs
// the hook once, the callee keeps the object, and the object's last drop frees it without the
// hook, as in Node (velt_vir type_kinds.rs `keeping_roots`: a hook using `this` other than
// through a field, #4085 item 3).
const kept = [];
class Base {
    id;
    constructor(id) {
        this.id = id;
    }
    enroll() {
        kept.push(this);
    }
    [Symbol.dispose]() {
        console.log(`dispose ${this.id}`);
        this.enroll();
    }
}
class Sub extends Base {
    enroll() {
        console.log(`sub enroll ${this.id}`);
        kept.push(this);
    }
}
function take() {
    const r = kept.pop();
    return r.id;
}
const ekept = [];
class R {
    id;
    constructor(id) {
        this.id = id;
    }
    enroll() {
        ekept.push(this);
    }
    [Symbol.dispose]() {
        console.log(`R dispose ${this.id}`);
        this.enroll();
    }
}
const fkept = [];
let keeper = (x) => {
    fkept.push(x);
};
class F {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`F dispose ${this.id}`);
        keeper(this);
    }
}
class Sink {
    take(x) {
        console.log(`sink ${x.id}`);
    }
}
class LoudSink extends Sink {
    items = [];
    take(x) {
        console.log(`loud ${x.id}`);
        this.items.push(x);
    }
}
const loud = new LoudSink();
const sink = loud;
class S {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`S dispose ${this.id}`);
        sink.take(this);
    }
}
const closures = [];
class C {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`C dispose ${this.id}`);
        closures.push(() => this.id * 10);
    }
}
const pool2 = [];
class N {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`N dispose ${this.id}`);
        const f = () => {
            const g = () => {
                pool2.push(this);
            };
            g();
        };
        f();
    }
}
function main() {
    {
        const env_1 = { stack: [], error: void 0, hasError: false };
        try {
            const a = __addDisposableResource(env_1, new Base(0), false);
        }
        catch (e_1) {
            env_1.error = e_1;
            env_1.hasError = true;
        }
        finally {
            __disposeResources(env_1);
        }
    }
    {
        const env_2 = { stack: [], error: void 0, hasError: false };
        try {
            const b = __addDisposableResource(env_2, new Sub(1), false);
        }
        catch (e_2) {
            env_2.error = e_2;
            env_2.hasError = true;
        }
        finally {
            __disposeResources(env_2);
        }
    }
    console.log(`kept ${kept.length}`);
    console.log(`took ${take()}`);
    console.log(`took ${take()}`);
    console.log(`kept ${kept.length}`);
    for (let i = 0; i < 3; i++) {
        const env_3 = { stack: [], error: void 0, hasError: false };
        try {
            const r = __addDisposableResource(env_3, new R(i), false);
        }
        catch (e_3) {
            env_3.error = e_3;
            env_3.hasError = true;
        }
        finally {
            __disposeResources(env_3);
        }
    }
    console.log(`ekept ${ekept.length}`);
    ekept.length = 0;
    for (let i = 0; i < 2; i++) {
        const env_4 = { stack: [], error: void 0, hasError: false };
        try {
            const f = __addDisposableResource(env_4, new F(i), false);
        }
        catch (e_4) {
            env_4.error = e_4;
            env_4.hasError = true;
        }
        finally {
            __disposeResources(env_4);
        }
    }
    console.log(`fkept ${fkept.length}`);
    fkept.length = 0;
    for (let i = 0; i < 2; i++) {
        const env_5 = { stack: [], error: void 0, hasError: false };
        try {
            const s = __addDisposableResource(env_5, new S(i), false);
        }
        catch (e_5) {
            env_5.error = e_5;
            env_5.hasError = true;
        }
        finally {
            __disposeResources(env_5);
        }
    }
    console.log(`items ${loud.items.length}`);
    loud.items = [];
    for (let i = 1; i < 3; i++) {
        const env_6 = { stack: [], error: void 0, hasError: false };
        try {
            const c = __addDisposableResource(env_6, new C(i), false);
        }
        catch (e_6) {
            env_6.error = e_6;
            env_6.hasError = true;
        }
        finally {
            __disposeResources(env_6);
        }
    }
    let t = 0;
    for (const f of closures) {
        t += f();
    }
    console.log(`closures ${closures.length} ${t}`);
    closures.length = 0;
    for (let i = 0; i < 3; i++) {
        const env_7 = { stack: [], error: void 0, hasError: false };
        try {
            const nn = __addDisposableResource(env_7, new N(i), false);
        }
        catch (e_7) {
            env_7.error = e_7;
            env_7.hasError = true;
        }
        finally {
            __disposeResources(env_7);
        }
    }
    console.log(`pool2 ${pool2.length}`);
    pool2.length = 0;
    console.log("end");
}
main();
