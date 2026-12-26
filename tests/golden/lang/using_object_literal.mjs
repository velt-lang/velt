// Node twin of using_object_literal.velt: tsc's output (ES2022, `using` lowered by its helpers).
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
// An object literal with a `[Symbol.dispose]()` or `[Symbol.asyncDispose]()` method as a resource
// (#4121), with no type written: the method sees `this` and the variables around it, and the literal
// may have other members.
function order() {
    const env_6 = { stack: [], error: void 0, hasError: false };
    try {
        let open = 0;
        const a = __addDisposableResource(env_6, {
            [Symbol.dispose]() {
                console.log("a", open);
            },
        }, false);
        const b = __addDisposableResource(env_6, {
            name: "b",
            n: 2,
            [Symbol.dispose]() {
                open++;
                console.log("closed", this.name, this.n);
            },
        }, false);
        open++;
        b.n = 5;
        console.log("in", b.name, b.n);
    }
    catch (e_6) {
        env_6.error = e_6;
        env_6.hasError = true;
    }
    finally {
        __disposeResources(env_6);
    }
}
order();
const made = (n) => ({
    n,
    [Symbol.dispose]() {
        console.log("made", n);
    },
});
function loop() {
    const env_7 = { stack: [], error: void 0, hasError: false };
    try {
        const a = __addDisposableResource(env_7, made("a"), false);
        for (const i of [1, 2]) {
            const env_8 = { stack: [], error: void 0, hasError: false };
            try {
                const c = __addDisposableResource(env_8, made("c" + i), false);
                if (i === 1) {
                    continue;
                }
                console.log("second");
            }
            catch (e_7) {
                env_8.error = e_7;
                env_8.hasError = true;
            }
            finally {
                __disposeResources(env_8);
            }
        }
        return a.n;
    }
    catch (e_8) {
        env_7.error = e_8;
        env_7.hasError = true;
    }
    finally {
        __disposeResources(env_7);
    }
}
console.log(loop());
// Called as any method, as often as the program does.
const o = {
    v: 1,
    [Symbol.dispose]() {
        console.log("o", this.v);
    },
};
o[Symbol.dispose]();
o.v = 2;
o[Symbol.dispose]();
{
    const env_1 = { stack: [], error: void 0, hasError: false };
    try {
        const p = __addDisposableResource(env_1, o, false);
        p.v = 3;
    }
    catch (e_1) {
        env_1.error = e_1;
        env_1.hasError = true;
    }
    finally {
        __disposeResources(env_1);
    }
}
const arrow = { [Symbol.dispose]: () => console.log("arrow") };
{
    const env_2 = { stack: [], error: void 0, hasError: false };
    try {
        const q = __addDisposableResource(env_2, arrow, false);
    }
    catch (e_2) {
        env_2.error = e_2;
        env_2.hasError = true;
    }
    finally {
        __disposeResources(env_2);
    }
}
const both = {
    [Symbol.dispose]() {
        console.log("sync");
    },
    async [Symbol.asyncDispose]() {
        await null;
        console.log("async");
    },
};
{
    const env_3 = { stack: [], error: void 0, hasError: false };
    try {
        const x = __addDisposableResource(env_3, both, true);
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
{
    const env_4 = { stack: [], error: void 0, hasError: false };
    try {
        const x = __addDisposableResource(env_4, both, false);
    }
    catch (e_4) {
        env_4.error = e_4;
        env_4.hasError = true;
    }
    finally {
        __disposeResources(env_4);
    }
}
class Lock {
    held = false;
    take() {
        this.held = true;
        return {
            [Symbol.dispose]: () => {
                this.held = false;
            },
        };
    }
}
const lock = new Lock();
{
    const env_5 = { stack: [], error: void 0, hasError: false };
    try {
        const taken = __addDisposableResource(env_5, lock.take(), false);
        console.log(lock.held);
    }
    catch (e_5) {
        env_5.error = e_5;
        env_5.hasError = true;
    }
    finally {
        __disposeResources(env_5);
    }
}
console.log(lock.held);
// A generator that is left at a `yield`, and one that ends.
function* steps(d) {
    const env_9 = { stack: [], error: void 0, hasError: false };
    try {
        const x = __addDisposableResource(env_9, d, false);
        const y = __addDisposableResource(env_9, {
            [Symbol.dispose]() {
                console.log("step's own");
            },
        }, false);
        yield 1;
        yield 2;
    }
    catch (e_9) {
        env_9.error = e_9;
        env_9.hasError = true;
    }
    finally {
        __disposeResources(env_9);
    }
}
class Held {
    [Symbol.dispose]() {
        console.log("held");
    }
}
for (const v of steps(made("left"))) {
    console.log(v);
    break;
}
for (const v of steps(new Held())) {
    console.log(v);
    break;
}
console.log([...steps(new Held())].length);
