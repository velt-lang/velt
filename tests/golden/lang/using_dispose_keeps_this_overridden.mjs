// Node twin of using_dispose_keeps_this_overridden.velt: tsc's output (ES2022, `using` lowered by its
// helpers), which prints using_dispose_keeps_this_overridden.out on Node 22.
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
// Hooks that keep `this` in a hierarchy where a hook is overridden, or comes from an interface
// (whose `this` sema borrows whatever the body does): a subclass's hook keeping `this` under a
// base hook that does not, used through either type; a base hook keeping `this` beside an
// override that does not, and one that does; an interface's hook. `using` runs the hook once and
// the object lives on where the hook put it; its last drop frees it without the hook, as in Node
// (velt_vir type_kinds.rs `keeping_roots`, glue/dispose_keeps.rs, #4085 item 3).
class Base {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`Base dispose ${this.id}`);
    }
}
class Keeper extends Base {
    [Symbol.dispose]() {
        console.log(`Keeper dispose ${this.id}`);
        kept.push(this);
    }
}
let kept = [];
class KBase {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`KBase dispose ${this.id}`);
        kkept.push(this);
    }
}
class Plain extends KBase {
    [Symbol.dispose]() {
        console.log(`Plain dispose ${this.id}`);
    }
}
class Both extends KBase {
    [Symbol.dispose]() {
        console.log(`Both dispose ${this.id}`);
        kkept.push(this);
    }
}
let kkept = [];
class R {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`R dispose ${this.id}`);
        rs.push(this);
    }
}
let rs = [];
// A pool of a class and its subclass, each `using`'d again out of it: an object kept the second
// time keeps the table that runs no hook (a `Disposed` table links to itself), so clearing the
// pool runs no hook.
const pool = [];
let pn = 0;
class PB {
    id = 0;
    [Symbol.dispose]() {
        pn += 1;
        console.log(`PB dispose ${this.id}`);
        pool.push(this);
    }
}
class PD extends PB {
    [Symbol.dispose]() {
        pn += 2;
        console.log(`PD dispose ${this.id}`);
        pool.push(this);
    }
}
function get(i) {
    const p = pool.pop();
    if (p != undefined) {
        return p;
    }
    const o = i % 2 == 0 ? new PD() : new PB();
    o.id = i;
    return o;
}
function pooled() {
    for (let i = 0; i < 4; i++) {
        const env_1 = { stack: [], error: void 0, hasError: false };
        try {
            const p = __addDisposableResource(env_1, get(i), false);
        }
        catch (e_1) {
            env_1.error = e_1;
            env_1.hasError = true;
        }
        finally {
            __disposeResources(env_1);
        }
    }
    console.log(`n ${pn} pool ${pool.length}`);
    pool.length = 0;
    console.log("cleared");
}
function main() {
    {
        const env_2 = { stack: [], error: void 0, hasError: false };
        try {
            const k = __addDisposableResource(env_2, new Keeper(5), false);
        }
        catch (e_2) {
            env_2.error = e_2;
            env_2.hasError = true;
        }
        finally {
            __disposeResources(env_2);
        }
    }
    {
        const env_3 = { stack: [], error: void 0, hasError: false };
        try {
            const b = __addDisposableResource(env_3, new Keeper(6), false);
        }
        catch (e_3) {
            env_3.error = e_3;
            env_3.hasError = true;
        }
        finally {
            __disposeResources(env_3);
        }
    }
    {
        const env_4 = { stack: [], error: void 0, hasError: false };
        try {
            const c = __addDisposableResource(env_4, new Base(7), false);
        }
        catch (e_4) {
            env_4.error = e_4;
            env_4.hasError = true;
        }
        finally {
            __disposeResources(env_4);
        }
    }
    console.log(`kept ${kept.length}`);
    kept = [];
    {
        const env_5 = { stack: [], error: void 0, hasError: false };
        try {
            const a = __addDisposableResource(env_5, new KBase(1), false);
        }
        catch (e_5) {
            env_5.error = e_5;
            env_5.hasError = true;
        }
        finally {
            __disposeResources(env_5);
        }
    }
    {
        const env_6 = { stack: [], error: void 0, hasError: false };
        try {
            const p = __addDisposableResource(env_6, new Plain(2), false);
        }
        catch (e_6) {
            env_6.error = e_6;
            env_6.hasError = true;
        }
        finally {
            __disposeResources(env_6);
        }
    }
    {
        const env_7 = { stack: [], error: void 0, hasError: false };
        try {
            const b = __addDisposableResource(env_7, new Both(3), false);
        }
        catch (e_7) {
            env_7.error = e_7;
            env_7.hasError = true;
        }
        finally {
            __disposeResources(env_7);
        }
    }
    console.log(`kkept ${kkept.length}`);
    kkept = [];
    for (let i = 0; i < 2; i++) {
        const env_8 = { stack: [], error: void 0, hasError: false };
        try {
            const r = __addDisposableResource(env_8, new R(i), false);
        }
        catch (e_8) {
            env_8.error = e_8;
            env_8.hasError = true;
        }
        finally {
            __disposeResources(env_8);
        }
    }
    console.log(`rs ${rs.length}`);
    rs = [];
    pooled();
    console.log("end");
}
main();
