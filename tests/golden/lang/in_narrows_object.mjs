// check: no leaks
// `"k" in x` gives an `object` the property `k`, an `unknown`, as TypeScript's `object & Record<"k",
// unknown>` has it: in a variable, a field path and a type guard, until the variable is assigned.
// It was a compile error (#6527). Node twin: in_narrows_object.mjs.
function isErr(x) {
    return typeof x === "object" && x !== null && "code" in x && typeof x.code === "number";
}
console.log(isErr({ code: 1 }), isErr({ code: "1" }), isErr(null), isErr(3));
function text(u) {
    if (typeof u === "object" && u !== null && "c" in u) {
        const c = u.c;
        if (typeof c === "string")
            return c.toUpperCase();
        if (typeof u.c === "number")
            return u.c.toFixed(1);
        return `other ${typeof u.c}`;
    }
    return "none";
}
console.log(text({ c: "q" }), text({ c: 2 }), text({ c: null }), text({ d: 1 }), text([1]));
function msg(e) {
    if (e && typeof e === "object" && "message" in e && typeof e.message === "string")
        return e.message;
    return String(e);
}
try {
    throw new Error("boom");
}
catch (e) {
    console.log(msg(e));
}
console.log(msg({ message: 5 }), msg("s"), msg({ message: "own" }));
function deep(o) { if (!("a" in o))
    return "no a"; if (typeof o.a === "object" && o.a !== null && "b" in o.a)
    return o.a.b; return o.a; }
console.log(deep({}), deep({ a: 1 }), deep({ a: { b: [1] } }), deep({ a: null }));
class R {
    data = { k: 3 };
    get() { const d = this.data; return typeof d === "object" && d !== null && "k" in d ? d.k : undefined; }
}
console.log(new R().get());
function both(x) { return "p" in x && "q" in x && x.p === x.q; }
console.log(both({ p: 1, q: 1 }), both({ p: 1 }), both({ p: "1", q: 1 }));
let v = { z: 1 };
if (typeof v === "object" && v !== null && "z" in v) {
    console.log(v.z);
    v = 5;
}
console.log(v);
const has = (x) => typeof x === "object" && x !== null && "then" in x && typeof x.then === "function";
console.log(has(Promise.resolve(1)), has({ then: 1 }), has({ then() { } }));
const top = { k: { n: 1 }, f: () => 2 };
if (typeof top === "object" && top !== null && "k" in top && "f" in top) {
    console.log(typeof top.k, typeof top["k"], typeof top.f === "function" ? top.f() : "no");
    const { k } = top;
    console.log(k);
}
function opt(o) { return o && "a" in o ? String(o.a) : "none"; }
console.log(opt({ a: 1 }), opt(null), opt({}));
function not(o) { if (!("a" in o) || typeof o.a !== "string")
    return "bad"; return o.a.trim(); }
console.log(not({ a: " x " }), not({ a: 1 }), not({}));
const viaClosure = (o) => { if ("a" in o) {
    const g = () => o.a;
    return g();
} return 0; };
console.log(viaClosure({ a: "closure" }));
// Nested, after an early return, called, passed on whole, assigned, one of two keys, in a catch.
function nested(x) { if (typeof x === "object" && x !== null && "inner" in x && typeof x.inner === "object" && x.inner !== null && "deep" in x.inner)
    return "deep " + String(x.inner.deep); return "no"; }
console.log(nested({ inner: { deep: 1 } }), nested({ inner: {} }), nested({ inner: null }), nested({}));
function early(x) { if (!("k" in x) || !("m" in x))
    return "early"; return `${typeof x.k} ${typeof x.m}`; }
console.log(early({ k: 1, m: "s" }), early({ k: 1 }));
function call(x) { if ("f" in x && typeof x.f === "function")
    return x.f(3); return "none"; }
console.log(call({ f: (n) => n * 2 }), call({ f: 1 }));
function whole(x) { if ("k" in x) {
    const y = x;
    const m = new Set([x]);
    console.log(x, y === x, m.has(x));
    return same(x, y);
} return false; }
function same(a, b) { return a === b; }
const obj = { k: 1, other: "kept" };
console.log(whole(obj), Object.keys(obj));
function reassigned() { let x = { k: 1 }; if ("k" in x) {
    console.log(x.k);
    x = { z: 2 };
    console.log(x, "k" in x);
    if ("z" in x)
        console.log(x.z);
} }
reassigned();
function either(x) { return "a" in x || "b" in x ? "one" : "neither"; }
console.log(either({ a: 1 }), either({ b: 1 }), either({}));
function caught() { try {
    throw { code: 7, msg: undefined };
}
catch (e) {
    if (typeof e === "object" && e !== null && "code" in e && "msg" in e)
        console.log(e.code, e.msg, e.msg === undefined);
} }
caught();
function changed(x) { const o = x; if ("k" in o) {
    x.k = 5;
    console.log(o.k);
} }
changed({ k: 1 });
export {};
