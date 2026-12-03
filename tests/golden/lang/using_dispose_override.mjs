// Node twin of using_dispose_override.velt: tsc's output (ES2022, `using` lowered by its helpers) of the
// program with `main();` appended, which prints using_dispose_override.out on Node 22.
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
class Inner {
    [Symbol.dispose]() {
        // Dropped with its owner, also when the owner's hook threw.
    }
}
class Base {
    name;
    inner = new Inner();
    constructor(name) {
        this.name = name;
    }
    [Symbol.dispose]() {
        console.log(`base dispose ${this.name}`);
        throw new RangeError(`base ${this.name}`);
    }
}
class Derived extends Base {
    // A field of the subclass's own: dropped too when the object is disposed as a `Base`.
    extra;
    constructor(name) {
        super(name);
        this.extra = `${name}-extra`;
    }
    [Symbol.dispose]() {
        console.log(`derived dispose ${this.name} ${this.extra}`);
        throw new TypeError(`derived ${this.name}`);
    }
}
function make(derived) {
    return derived ? new Derived("d") : new Base("b");
}
function viaBase(derived) {
    const env_1 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_1, make(derived), false);
        console.log(`using ${r.name}`);
    }
    catch (e_1) {
        env_1.error = e_1;
        env_1.hasError = true;
    }
    finally {
        __disposeResources(env_1);
    }
}
function maybe(have) {
    const env_2 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_2, have ? new Base("n") : null, false);
        console.log(`have ${have}`);
    }
    catch (e_2) {
        env_2.error = e_2;
        env_2.hasError = true;
    }
    finally {
        __disposeResources(env_2);
    }
}
class AsyncRes {
    async [Symbol.asyncDispose]() {
        console.log("async dispose");
        throw new Error("async close failed");
    }
}
async function asyncBody() {
    const env_3 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_3, new AsyncRes(), true);
        throw new Error("async body failed");
    }
    catch (e_3) {
        env_3.error = e_3;
        env_3.hasError = true;
    }
    finally {
        const result_1 = __disposeResources(env_3);
        if (result_1)
            await result_1;
    }
}
async function main() {
    for (const d of [false, true]) {
        try {
            viaBase(d);
        }
        catch (e) {
            console.log(`caught ${e.name}: ${e.message}`);
        }
    }
    for (const h of [true, false]) {
        try {
            maybe(h);
        }
        catch (e) {
            console.log(`caught ${e.message}`);
        }
    }
    try {
        await asyncBody();
    }
    catch (e) {
        const s = e;
        console.log(`caught ${s.message}`);
        console.log(`error ${s.error.message}`);
        console.log(`suppressed ${s.suppressed.message}`);
    }
}
main();
