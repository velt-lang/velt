// Node twin of using_interface.velt: tsc's output (ES2022, `using` lowered by its helpers).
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
// `using`, `await using` and an explicit `[Symbol.dispose]()` of a value typed as an interface
// (#4121): the hook of whatever it holds runs once per call or block, whoever else holds the object,
// and never again when the object is freed. `Disposable` and `AsyncDisposable` are globals.
class Named {
    name;
    times = 0;
    constructor(name) {
        this.name = name;
    }
    [Symbol.dispose]() {
        this.times++;
        console.log("closed", this.name, this.times);
    }
}
class Loud extends Named {
    [Symbol.dispose]() {
        console.log("loud");
        super[Symbol.dispose]();
    }
}
class Failing {
    [Symbol.dispose]() {
        throw new RangeError("dispose");
    }
}
const literal = (name) => ({
    [Symbol.dispose]() {
        console.log("literal", name);
    },
});
function leave(d, how) {
    const env_3 = { stack: [], error: void 0, hasError: false };
    try {
        const x = __addDisposableResource(env_3, d, false);
        if (how === 1) {
            return 1;
        }
        if (how === 2) {
            throw new Error("body");
        }
        console.log("to the end");
        return 0;
    }
    catch (e_3) {
        env_3.error = e_3;
        env_3.hasError = true;
    }
    finally {
        __disposeResources(env_3);
    }
}
for (const how of [0, 1, 2]) {
    for (const make of [
        () => new Named("n"),
        () => new Loud("l"),
        () => literal("o"),
        () => new Failing(),
    ]) {
        try {
            console.log(leave(make(), how));
        }
        catch (e) {
            const s = e;
            console.log(s.name, s.error?.message, s.suppressed?.message);
        }
    }
}
// Held by something else too.
const held = new Named("held");
function twice(d) {
    const env_4 = { stack: [], error: void 0, hasError: false };
    try {
        const x = __addDisposableResource(env_4, d, false);
        d[Symbol.dispose]();
    }
    catch (e_4) {
        env_4.error = e_4;
        env_4.hasError = true;
    }
    finally {
        __disposeResources(env_4);
    }
}
twice(held);
{
    const env_1 = { stack: [], error: void 0, hasError: false };
    try {
        const again = __addDisposableResource(env_1, held, false);
    }
    catch (e_1) {
        env_1.error = e_1;
        env_1.hasError = true;
    }
    finally {
        __disposeResources(env_1);
    }
}
console.log("still", held.name, held.times);
const all = [held, literal("in an array"), new Loud("also")];
for (const d of all) {
    d[Symbol.dispose]();
}
function maybe(d) {
    const env_5 = { stack: [], error: void 0, hasError: false };
    try {
        const x = __addDisposableResource(env_5, d, false);
        console.log("maybe", d === null);
    }
    catch (e_5) {
        env_5.error = e_5;
        env_5.hasError = true;
    }
    finally {
        __disposeResources(env_5);
    }
}
maybe(null);
maybe(literal("given"));
class Twofold {
    async [Symbol.asyncDispose]() {
        await null;
        console.log("async");
    }
    [Symbol.dispose]() {
        console.log("sync");
    }
}
function handle(h) {
    const env_6 = { stack: [], error: void 0, hasError: false };
    try {
        const x = __addDisposableResource(env_6, h, false);
        return x.id;
    }
    catch (e_6) {
        env_6.error = e_6;
        env_6.hasError = true;
    }
    finally {
        __disposeResources(env_6);
    }
}
console.log(handle({
    id: 7,
    [Symbol.dispose]() {
        console.log("handle", this.id);
    },
}));
async function awaited(d) {
    const env_7 = { stack: [], error: void 0, hasError: false };
    try {
        const x = __addDisposableResource(env_7, d, true);
        console.log("in");
    }
    catch (e_7) {
        env_7.error = e_7;
        env_7.hasError = true;
    }
    finally {
        const result_1 = __disposeResources(env_7);
        if (result_1)
            await result_1;
    }
}
await awaited(new Twofold());
await awaited({
    async [Symbol.asyncDispose]() {
        console.log("async literal");
    },
});
{
    const env_2 = { stack: [], error: void 0, hasError: false };
    try {
        const s = __addDisposableResource(env_2, new Twofold(), false);
    }
    catch (e_2) {
        env_2.error = e_2;
        env_2.hasError = true;
    }
    finally {
        __disposeResources(env_2);
    }
}
