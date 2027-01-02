// Node twin of using_given_on.velt: tsc's output (ES2022, `using` lowered by its helpers),
// which prints using_given_on.out on Node 22.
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
// A `using` variable made for its block whose object something else comes to hold there: what an
// override, an interface's method, a callback or its own constructor puts it into, or a closure.
// Each finds it disposed after the block, and the last of them runs the hook no second time (#7738).
class Res {
    name;
    closed = 0;
    constructor(name) {
        this.name = name;
    }
    keeps(into) { }
    touch() { }
    [Symbol.dispose]() {
        this.closed += 1;
        console.log("close", this.name, this.closed);
    }
}
class Enrolls extends Res {
    keeps(into) {
        into.push(this);
    }
}
class Registered {
    closed = 0;
    constructor(into) {
        into.push(this);
    }
    [Symbol.dispose]() {
        this.closed += 1;
    }
}
class Box {
    held = null;
    put(r) {
        this.held = r;
    }
}
function byOverride(into) {
    const env_1 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_1, new Enrolls("by an override"), false);
        r.keeps(into);
    }
    catch (e_1) {
        env_1.error = e_1;
        env_1.hasError = true;
    }
    finally {
        __disposeResources(env_1);
    }
}
function byInterface(s) {
    const env_2 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_2, new Res("by an interface"), false);
        s.put(r);
    }
    catch (e_2) {
        env_2.error = e_2;
        env_2.hasError = true;
    }
    finally {
        __disposeResources(env_2);
    }
}
function byCallback(give) {
    const env_3 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_3, new Res("by a callback"), false);
        give(r);
    }
    catch (e_3) {
        env_3.error = e_3;
        env_3.hasError = true;
    }
    finally {
        __disposeResources(env_3);
    }
}
function captured() {
    const env_4 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_4, new Res("captured"), false);
        return () => r.closed;
    }
    catch (e_4) {
        env_4.error = e_4;
        env_4.hasError = true;
    }
    finally {
        __disposeResources(env_4);
    }
}
function open(name, all) {
    const r = new Res(name);
    all.push(r);
    return r;
}
function opened(all) {
    const env_5 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_5, open("by what opened it", all), false);
    }
    catch (e_5) {
        env_5.error = e_5;
        env_5.hasError = true;
    }
    finally {
        __disposeResources(env_5);
    }
}
function alone() {
    const env_6 = { stack: [], error: void 0, hasError: false };
    try {
        const r = __addDisposableResource(env_6, new Res("alone"), false);
        r.touch();
    }
    catch (e_6) {
        env_6.error = e_6;
        env_6.hasError = true;
    }
    finally {
        __disposeResources(env_6);
    }
}
function main() {
    const all = [];
    byOverride(all);
    byCallback((r) => {
        all.push(r);
    });
    opened(all);
    console.log(all.map((r) => `${r.name} ${r.closed}`).join(", "));
    all.length = 0;
    const box = new Box();
    byInterface(box);
    console.log(box.held.name, box.held.closed);
    box.held = null;
    console.log(captured()());
    const registered = [];
    {
        const env_7 = { stack: [], error: void 0, hasError: false };
        try {
            const r = __addDisposableResource(env_7, new Registered(registered), false);
        }
        catch (e_7) {
            env_7.error = e_7;
            env_7.hasError = true;
        }
        finally {
            __disposeResources(env_7);
        }
    }
    console.log(registered[0].closed);
    alone();
    console.log("end");
}
main();
export {};
