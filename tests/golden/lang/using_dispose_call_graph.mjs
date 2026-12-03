// Node twin of using_dispose_call_graph.velt: tsc's output (ES2022, `using` lowered by its helpers),
// which prints using_dispose_call_graph.out on Node 22.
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
// A `[Symbol.dispose]()` hook calling into a class whose methods all call each other through
// `this`, none keeping it: whether the hook may keep `this` is found in time linear in the calls
// (velt_vir type_kinds.rs `Keeps`; walking each path took minutes from about 13 methods), and
// the class is not marked: `using` runs the hook once, as in Node.
class P {
    n = 0;
    m0(d) {
        this.n += 1;
        if (d > 0) {
            this.m1(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m1(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m2(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m3(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m2(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m4(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m5(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m6(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m7(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m8(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m9(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m10(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m11(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m12(d - 1);
            this.m13(d - 1);
        }
    }
    m12(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m13(d - 1);
        }
    }
    m13(d) {
        this.n += 1;
        if (d > 0) {
            this.m0(d - 1);
            this.m1(d - 1);
            this.m2(d - 1);
            this.m3(d - 1);
            this.m4(d - 1);
            this.m5(d - 1);
            this.m6(d - 1);
            this.m7(d - 1);
            this.m8(d - 1);
            this.m9(d - 1);
            this.m10(d - 1);
            this.m11(d - 1);
            this.m12(d - 1);
        }
    }
    [Symbol.dispose]() {
        this.m0(1);
        console.log(`P dispose ${this.n}`);
    }
}
function main() {
    let total = 0;
    for (let i = 0; i < 3; i++) {
        const env_1 = { stack: [], error: void 0, hasError: false };
        try {
            const p = __addDisposableResource(env_1, new P(), false);
            p.m1(0);
            total += p.n;
        }
        catch (e_1) {
            env_1.error = e_1;
            env_1.hasError = true;
        }
        finally {
            __disposeResources(env_1);
        }
    }
    console.log(`total ${total}`);
}
main();
