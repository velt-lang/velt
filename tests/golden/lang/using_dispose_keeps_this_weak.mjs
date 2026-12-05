// Node twin of using_dispose_keeps_this_weak.velt: tsc's output (ES2022, `using` lowered by its helpers),
// which prints using_dispose_keeps_this_weak.out on Node 22.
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
// A hook that keeps `this`, in a class a `WeakRef` reaches (weak-capable: its count word may have
// `RC_WEAK`, which only its release reads): `using` runs the hook while the object still has its
// reference, a pool takes the object back and gives it out again, and when the pool lets it go
// its last drop frees it without running the hook again, as Node runs it once per `using`; a
// hook that only makes a `WeakRef` of `this` (weakly held when the hook returns) frees it
// (velt_vir glue/dispose_keeps.rs, #4085 item 3).
class W {
    id;
    uses = 0;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        this.uses++;
        console.log(`W dispose ${this.id} ${this.uses}`);
        if (this.uses < 3) {
            wpool.push(this);
        }
    }
}
let wpool = [];
let next = 1;
function work() {
    const env_1 = { stack: [], error: void 0, hasError: false };
    try {
        const c = wpool.pop();
        const w = __addDisposableResource(env_1, c != null ? c : new W(next++), false);
        return w.id;
    }
    catch (e_1) {
        env_1.error = e_1;
        env_1.hasError = true;
    }
    finally {
        __disposeResources(env_1);
    }
}
class V {
    id;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        console.log(`V dispose ${this.id}`);
        vrefs.push(new WeakRef(this));
        if (this.id == 0) {
            vkept.push(this);
        }
    }
}
let vrefs = [];
let vkept = [];
function weakSelf(id) {
    const env_2 = { stack: [], error: void 0, hasError: false };
    try {
        const v = __addDisposableResource(env_2, new V(id), false);
        return v.id;
    }
    catch (e_2) {
        env_2.error = e_2;
        env_2.hasError = true;
    }
    finally {
        __disposeResources(env_2);
    }
}
function main() {
    const env_3 = { stack: [], error: void 0, hasError: false };
    try {
        console.log(`v ${weakSelf(1) + weakSelf(2)} refs ${vrefs.length}`);
        vrefs = [];
        const probe = new W(100);
        const ref = new WeakRef(probe);
        let s = 0;
        for (let i = 0; i < 7; i++) {
            s += work();
        }
        console.log(`s ${s} pool ${wpool.length} probe ${ref.deref().id}`);
        wpool = [];
        console.log("cleared");
        for (let i = 0; i < 2; i++) {
            s += work();
        }
        console.log(`s ${s} pool ${wpool.length}`);
        wpool = [];
        const last = __addDisposableResource(env_3, probe, false);
    }
    catch (e_3) {
        env_3.error = e_3;
        env_3.hasError = true;
    }
    finally {
        __disposeResources(env_3);
    }
}
main();
