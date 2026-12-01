// Node twin of using_dispose_ctor_fields.velt: tsc's output (ES2022, `using` lowered by its helpers) of the
// program with `main();` appended, which prints using_dispose_ctor_fields.out on Node 22.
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
// A constructor that declares a `using` before it assigns its fields (#3902): the rest of its
// body runs in the cleanup's `try`, whose `catch` always rethrows, so those assignments count
// for the fields, as do ones in a `try` whose `catch` rethrows or in a `try...finally`.
class Res {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`dispose ${this.id}`);
    }
}
class Holder {
    n;
    m;
    constructor(k) {
        const env_1 = { stack: [], error: void 0, hasError: false };
        try {
            const r = __addDisposableResource(env_1, new Res(k), false);
            this.n = r.id + 1;
            this.m = `m${k}`;
        }
        catch (e_1) {
            env_1.error = e_1;
            env_1.hasError = true;
        }
        finally {
            __disposeResources(env_1);
        }
    }
}
class Nested {
    a;
    b;
    constructor(k) {
        const env_2 = { stack: [], error: void 0, hasError: false };
        try {
            const outer = __addDisposableResource(env_2, new Res(k), false);
            {
                const env_3 = { stack: [], error: void 0, hasError: false };
                try {
                    const inner = __addDisposableResource(env_3, new Res(k + 1), false);
                    console.log(`inner ${inner.id}`);
                }
                catch (e_2) {
                    env_3.error = e_2;
                    env_3.hasError = true;
                }
                finally {
                    __disposeResources(env_3);
                }
            }
            this.a = outer.id;
            this.b = "b";
        }
        catch (e_3) {
            env_2.error = e_3;
            env_2.hasError = true;
        }
        finally {
            __disposeResources(env_2);
        }
    }
}
class Rethrows {
    x;
    y;
    constructor(k) {
        try {
            this.x = k;
        }
        catch (e) {
            throw e;
        }
        try {
            console.log("try");
        }
        finally {
            this.y = k * 2;
        }
    }
}
function main() {
    const h = new Holder(1);
    console.log(`holder ${h.n} ${h.m}`);
    const n = new Nested(5);
    console.log(`nested ${n.a} ${n.b}`);
    const r = new Rethrows(3);
    console.log(`rethrows ${r.x} ${r.y}`);
}
main();
