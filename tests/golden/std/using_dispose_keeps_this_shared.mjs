// Node twin of using_dispose_keeps_this_shared.velt: tsc's output (ES2022, `using` lowered by its helpers)
// with a one-thread RwLock, which prints using_dispose_keeps_this_shared.out on Node 22.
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
class RwLock {
    v;
    constructor(v) { this.v = v; }
    read(f) { return f(this.v); }
    write(f) { return f(this.v); }
}
// check: no leaks
// A `using` of an object whose class's hook keeps `this`, while something else holds it too: the
// pool and another variable, a `Map`, a `WeakRef` the hook made last time (weakly held), or an
// `RwLock`'s value's type (lock-set). The hook runs at the scope's end each time, as in
// JavaScript, and the object lives on where the other reference holds it; its last drop frees it
// without the hook (velt_vir rc.rs `is_unique`, glue/dispose_keeps.rs, #4085 item 3).
class W {
    id;
    uses = 0;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        this.uses++;
        console.log(`W dispose ${this.id} ${this.uses}`);
        if (this.uses < 3 && this.id < 7) {
            refs.push(new WeakRef(this));
            wpool.push(this);
        }
    }
}
let wpool = [];
let refs = [];
let next = 1;
function weakWork() {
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
function weak() {
    const env_2 = { stack: [], error: void 0, hasError: false };
    try {
        const probe = __addDisposableResource(env_2, new W(7), false);
        const ref = new WeakRef(probe);
        let s = 0;
        for (let i = 0; i < 7; i++) {
            s += weakWork();
        }
        console.log(`weak s ${s} pool ${wpool.length} refs ${refs.length} probe ${ref.deref().id}`);
        wpool = [];
        refs = [];
    }
    catch (e_2) {
        env_2.error = e_2;
        env_2.hasError = true;
    }
    finally {
        __disposeResources(env_2);
    }
}
class Owner {
    items = [];
}
class C {
    id;
    uses = 0;
    owner;
    constructor(id, owner) {
        this.id = id;
        this.owner = owner;
    }
    [Symbol.dispose]() {
        this.uses++;
        console.log(`C dispose ${this.id} ${this.uses}`);
        if (this.uses < 3 && this.id < 100) {
            const o = this.owner;
            o.items.push(this);
        }
    }
}
function lockWork(o, id) {
    const env_3 = { stack: [], error: void 0, hasError: false };
    try {
        const c = o.items.pop();
        const w = __addDisposableResource(env_3, c != null ? c : new C(id, o), false);
        return w.id;
    }
    catch (e_3) {
        env_3.error = e_3;
        env_3.hasError = true;
    }
    finally {
        __disposeResources(env_3);
    }
}
function locked() {
    const o = new Owner();
    const lock = new RwLock({ items: [new C(100, o)] });
    let s = 0;
    for (let i = 0; i < 5; i++) {
        s += lockWork(o, i + 1);
    }
    s += lock.read((x) => x.items[0].id + x.items.length);
    lock.write((x) => {
        x.items.push(new C(200, o));
        while (x.items.length > 0) {
            const env_4 = { stack: [], error: void 0, hasError: false };
            try {
                const c = __addDisposableResource(env_4, x.items.pop(), false);
            }
            catch (e_4) {
                env_4.error = e_4;
                env_4.hasError = true;
            }
            finally {
                __disposeResources(env_4);
            }
        }
    });
    console.log(`lock s ${s} pool ${o.items.length}`);
    o.items = [];
}
class P {
    id;
    uses = 0;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        this.uses++;
        console.log(`P dispose ${this.id} ${this.uses}`);
        if (this.uses < 3) {
            ppool.push(this);
        }
    }
}
let ppool = [];
function pooledWork() {
    const env_5 = { stack: [], error: void 0, hasError: false };
    try {
        const c = ppool.pop();
        const p = __addDisposableResource(env_5, c != null ? c : new P(9), false);
        return p.id;
    }
    catch (e_5) {
        env_5.error = e_5;
        env_5.hasError = true;
    }
    finally {
        __disposeResources(env_5);
    }
}
function heldElsewhere() {
    const first = new P(5);
    ppool.push(first);
    let s = 0;
    for (let i = 0; i < 4; i++) {
        s += pooledWork();
    }
    console.log(`held s ${s} pool ${ppool.length} first ${first.uses}`);
    ppool = [];
}
class R {
    id;
    uses = 0;
    constructor(id) {
        this.id = id;
    }
    [Symbol.dispose]() {
        this.uses++;
        console.log(`R dispose ${this.id} ${this.uses}`);
        reg.set(this.id, this);
    }
}
let reg = new Map();
function inMap() {
    for (let i = 1; i <= 3; i++) {
        const env_6 = { stack: [], error: void 0, hasError: false };
        try {
            const r = __addDisposableResource(env_6, new R(i), false);
        }
        catch (e_6) {
            env_6.error = e_6;
            env_6.hasError = true;
        }
        finally {
            __disposeResources(env_6);
        }
    }
    const r3 = reg.get(3);
    {
        const env_7 = { stack: [], error: void 0, hasError: false };
        try {
            const again = __addDisposableResource(env_7, r3, false);
        }
        catch (e_7) {
            env_7.error = e_7;
            env_7.hasError = true;
        }
        finally {
            __disposeResources(env_7);
        }
    }
    console.log(`map ${reg.size} r3 ${r3.uses}`);
    reg = new Map();
}
inMap();
heldElsewhere();
weak();
locked();
weak();
