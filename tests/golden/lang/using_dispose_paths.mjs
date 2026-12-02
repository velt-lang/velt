// Node twin of using_dispose_paths.velt: tsc's output (ES2022, `using` lowered by its helpers) of the
// program with `main();` appended, which prints using_dispose_paths.out on Node 22.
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
class CloseError extends Error {
    code;
    constructor(code) {
        super(`close ${code}`);
        this.code = code;
    }
}
class Res {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`dispose ${this.id}`);
        if (this.id < 0) {
            throw new CloseError(-this.id);
        }
    }
}
async function tick() { }
async function acrossAwait(id) {
    const env_1 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_1, new Res(id), false);
        await tick();
        console.log(`after await ${r.id}`);
        return r.id * 10;
    }
    catch (e_1) {
        env_1.error = e_1;
        env_1.hasError = true;
    }
    finally {
        __disposeResources(env_1);
    }
}
function ownCatch() {
    const env_2 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_2, new Res(5), false);
        try {
            throw new Error("inner");
        }
        catch (e) {
            return `handled ${e.message}`;
        }
    }
    catch (e_2) {
        env_2.error = e_2;
        env_2.hasError = true;
    }
    finally {
        __disposeResources(env_2);
    }
}
function value(id) {
    const env_3 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_3, new Res(id), false);
        return r.id + 1;
    }
    catch (e_3) {
        env_3.error = e_3;
        env_3.hasError = true;
    }
    finally {
        __disposeResources(env_3);
    }
}
function* gen() {
    const env_4 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_4, new Res(7), false);
        yield 1;
        yield 2;
    }
    catch (e_4) {
        env_4.error = e_4;
        env_4.hasError = true;
    }
    finally {
        __disposeResources(env_4);
    }
}
const arrow = (id) => {
    const env_5 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_5, new Res(id), false);
        return id;
    }
    catch (e_5) {
        env_5.error = e_5;
        env_5.hasError = true;
    }
    finally {
        __disposeResources(env_5);
    }
};
function nested() {
    const env_6 = { stack: [], error: void 0, hasError: false };
    try {
        const outer = __addDisposableResource(env_6, new Res(-1), false);
        {
            const env_7 = { stack: [], error: void 0, hasError: false };
            try {
                const inner = __addDisposableResource(env_7, new Res(-2), false);
                console.log("nested body");
            }
            catch (e_6) {
                env_7.error = e_6;
                env_7.hasError = true;
            }
            finally {
                __disposeResources(env_7);
            }
        }
        console.log("unreached");
    }
    catch (e_7) {
        env_6.error = e_7;
        env_6.hasError = true;
    }
    finally {
        __disposeResources(env_6);
    }
}
async function main() {
    console.log(await acrossAwait(3));
    try {
        console.log(await acrossAwait(-4));
    }
    catch (e) {
        if (e instanceof CloseError) {
            console.log(`close error code ${e.code}`);
        }
    }
    console.log(ownCatch());
    console.log(value(8));
    try {
        value(-9);
    }
    catch (e) {
        console.log(`caught ${e.message}`);
    }
    for (const v of gen()) {
        console.log(`gen ${v}`);
    }
    console.log(arrow(11));
    try {
        nested();
    }
    catch (e) {
        const s = e;
        console.log(`nested ${s.message}`);
        console.log(`nested error ${s.error.message}`);
        console.log(`nested suppressed ${s.suppressed.message}`);
    }
}
main();
