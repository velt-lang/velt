// check: no leaks
// `a && b` on a missing object `a` is the nothing `a` is: `undefined` for a left-out field,
// `null` for a `T | null`, either for a value that may be both (#5598). `b` gives a value, `null`,
// `undefined` or nothing, and runs only when `a` is there.
class C {
    v = 1;
    n = null;
    u = undefined;
    o;
    k = "a";
    m() {
        return 7;
    }
    w() { }
}
const w = (x) => String(x);
function fields(p) {
    console.log("value", w(p.c && p.c.v), w(p.d && p.d.v), w(p.e && p.e.v));
    console.log("null", w(p.c && p.c.n), w(p.d && p.d.n), w(p.e && p.e.n));
    console.log("undefined", w(p.c && p.c.u), w(p.d && p.d.u), w(p.e && p.e.u));
    console.log("call", w(p.c && p.c.m()), w(p.d && p.d.m()), w(p.e && p.e.m()));
    console.log("void", w(p.c && p.c.w()), w(p.d && p.d.w()), w(p.e && p.e.w()));
    console.log("chain", w(p.c && p.c.o && p.c.o.v), w(p.d && p.d.o && p.d.o.v), w(p.e && p.c && p.d && 1));
    console.log("literal", w(p.c && null), w(p.d && null), w(p.c && undefined), w(p.d && undefined));
    const a = p.c && p.c.v;
    const b = p.d && p.d.v;
    const x = p.d && p.d.w();
    console.log(typeof a, a === undefined, typeof b, b === null, typeof x, x === null);
}
function variables(a, b, c, m) {
    console.log(w(a && a.length), w(b && b.length), w(c && c()), w(m && m.get("k")));
    const s = b && b[0];
    const t = a && a.find((x) => x > 5);
    console.log(typeof s, s, typeof t, t, `${a && a[0]}`, [a && 1, b && 2], { a: a && 1, b: b && 2 });
}
function fail() {
    throw new Error("ran");
}
function never(c, d) {
    try {
        const x = c && fail();
        const y = d && fail();
        return w(x) + " " + w(y);
    }
    catch (e) {
        return "thrown";
    }
}
function literal(c) {
    return c && "b";
}
function literalNull(c) {
    const x = c && "b";
    return x;
}
const arrow = (c) => c && c.v;
const arrowNull = (c) => c && c.v;
async function later(c) {
    return c && (await Promise.resolve(c.v));
}
async function laterNull(c) {
    return c && (await Promise.resolve(c.v));
}
function* each(c) {
    yield c && c.v;
}
function generic(x, f) {
    return w(x && f(x));
}
function genericNull(x, f) {
    return w(x && f(x));
}
class Holder {
    c;
    n = null;
    get x() {
        return this.c && this.c.v;
    }
    get y() {
        return this.n && this.n.v;
    }
}
async function main() {
    fields({ d: null });
    fields({ c: new C(), d: new C(), e: null });
    fields({ d: new C(), e: new C() });
    variables(undefined, null);
    variables([1], [0], () => 3, new Map([["k", 0]]));
    console.log(never(null, undefined), never(new C(), undefined), never(null, new C()));
    console.log(literal(undefined), literal(new C()), literalNull(null), literalNull(new C()));
    console.log(arrow(), arrowNull(null), await later(), await laterNull(null), await later(new C()));
    console.log([...each()], [undefined, new C()].map((c) => c && c.v), [null, new C()].map((c) => c && c.v));
    console.log(generic(undefined, (x) => 1), generic([1], (x) => x.length), generic([1], (x) => undefined));
    console.log(genericNull(null, (x) => 1), genericNull([1], (x) => null));
    const h = new Holder();
    console.log(h.x, h.y, JSON.stringify({ x: h.x, y: h.y }));
    let t = 5;
    t = h.c && h.c.v;
    console.log(t, (h.c && h.c.v) ?? 9, (h.n && h.n.v) || (h.c && h.c.v), (h.c && h.c.v) || (h.n && h.n.v));
}
main();
