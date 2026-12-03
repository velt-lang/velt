// Node twin of using_dispose_pool.velt: tsc's output (ES2022, `using` lowered by its helpers) of the
// program with `main();` appended, which prints using_dispose_pool.out on Node 22.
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
// A `using` declaration whose `[Symbol.dispose]()` keeps `this` (#3902): a pool's hook puts the
// object back, and the next `using` takes it out again. The hook takes `this` by value, so the
// cleanup passes it a share and the object lives on in the pool; each hook runs once.
class Conn {
    id;
    uses = 0;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`release ${this.id} after ${this.uses} uses`);
        pool.push(this);
    }
}
const pool = [];
let made = 0;
function take() {
    const c = pool.pop();
    if (c != null) {
        return c;
    }
    made++;
    return new Conn(made);
}
function work(n) {
    const env_1 = { stack: [], error: void 0, hasError: false };
    try {
        const c = __addDisposableResource(env_1, take(), false);
        c.uses++;
        if (n < 0) {
            throw new Error(`bad ${n}`);
        }
        return c.id * 10 + n;
    }
    catch (e_1) {
        env_1.error = e_1;
        env_1.hasError = true;
    }
    finally {
        __disposeResources(env_1);
    }
}
function main() {
    console.log(work(1));
    console.log(work(2));
    try {
        work(-3);
    }
    catch (e) {
        console.log(`caught ${e.message}`);
    }
    {
        const env_2 = { stack: [], error: void 0, hasError: false };
        try {
            const a = __addDisposableResource(env_2, take(), false);
            const b = __addDisposableResource(env_2, take(), false);
            console.log(`two ${a.id} ${b.id}`);
        }
        catch (e_2) {
            env_2.error = e_2;
            env_2.hasError = true;
        }
        finally {
            __disposeResources(env_2);
        }
    }
    console.log(`pool ${pool.length} made ${made}`);
}
main();
