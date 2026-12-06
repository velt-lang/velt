// Node twin of using_dispose_throws.velt: tsc's output (ES2022, `using` lowered by its helpers) of the
// program with `main();` appended, which prints using_dispose_throws.out on Node 22.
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
class Res {
    name;
    fail;
    constructor(name, fail) {
        this.name = name;
        this.fail = fail;
    }
    [Symbol.dispose]() {
        console.log(`dispose ${this.name}`);
        if (this.fail) {
            throw new Error(`close ${this.name} failed`);
        }
    }
}
function work() {
    const env_1 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_1, new Res("a", true), false);
        console.log("in");
    }
    catch (e_1) {
        env_1.error = e_1;
        env_1.hasError = true;
    }
    finally {
        __disposeResources(env_1);
    }
}
function two() {
    const env_2 = { stack: [], error: void 0, hasError: false };
    try {
        const a = __addDisposableResource(env_2, new Res("a", false), false);
        const b = __addDisposableResource(env_2, new Res("b", true), false);
        const c = __addDisposableResource(env_2, new Res("c", false), false);
        console.log("body");
    }
    catch (e_2) {
        env_2.error = e_2;
        env_2.hasError = true;
    }
    finally {
        __disposeResources(env_2);
    }
}
function bodyThrows() {
    const env_3 = { stack: [], error: void 0, hasError: false };
    try {
        const a = __addDisposableResource(env_3, new Res("a", true), false);
        const b = __addDisposableResource(env_3, new Res("b", false), false);
        throw new Error("body failed");
    }
    catch (e_3) {
        env_3.error = e_3;
        env_3.hasError = true;
    }
    finally {
        __disposeResources(env_3);
    }
}
function early(n) {
    const env_4 = { stack: [], error: void 0, hasError: false };
    try {
        const a = __addDisposableResource(env_4, new Res("early", false), false);
        if (n > 0) {
            return n * 2;
        }
        return 0;
    }
    catch (e_4) {
        env_4.error = e_4;
        env_4.hasError = true;
    }
    finally {
        __disposeResources(env_4);
    }
}
function loop() {
    for (let i = 0; i < 3; i++) {
        const env_5 = { stack: [], error: void 0, hasError: false };
        try {
            const r = __addDisposableResource(env_5, new Res(`loop${i}`, false), false);
            if (i == 0) {
                continue;
            }
            if (i == 2) {
                break;
            }
            console.log(`iteration ${i}`);
        }
        catch (e_5) {
            env_5.error = e_5;
            env_5.hasError = true;
        }
        finally {
            __disposeResources(env_5);
        }
    }
}
function main() {
    try {
        work();
    }
    catch (e) {
        console.log(`caught ${e.message}`);
    }
    try {
        two();
    }
    catch (e) {
        console.log(`caught ${e.message}`);
    }
    try {
        bodyThrows();
    }
    catch (e) {
        const s = e;
        console.log(`caught ${s.name}: ${s.message}`);
        console.log(`error ${s.error.message}`);
        console.log(`suppressed ${s.suppressed.message}`);
    }
    console.log(early(4));
    loop();
    console.log("after");
}
main();
