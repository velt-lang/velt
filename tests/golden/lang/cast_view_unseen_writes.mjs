function normalize(o) {
    const r = o;
    r.x = String(r.x);
    return r;
}
console.log(normalize({ x: 1, n: 2, z: 3 }).x === "1");
const once = { x: 5, n: 1 };
console.log(normalize(once).x === "5");
class Source {
    lo = 1;
    hi = 2;
    step = 1;
    constructor(hi) {
        this.hi = hi;
    }
}
class Opener {
    opened = 0;
    open(o) {
        const r = o;
        r.lo = null;
        this.opened++;
        return r;
    }
}
const opener = new Opener();
const through = (o) => opener.open(o);
const make = (hi) => new Source(hi);
console.log(through(new Source(3)).lo, through(make(4)).hi);
console.log(opener.open({ lo: 1, hi: 5, k: 0 }).lo, opener.opened);
class Chain {
    v = 1;
    next = { v: 2, next: null, k: 1 };
    k = 0;
}
function cut(o) {
    const l = o;
    l.next = null;
    return JSON.stringify(l);
}
console.log(cut(new Chain()));
const inner = { n: 1, k: 2 };
function fill(o) {
    const h = o;
    h.m.n = 3;
    h.x = 9;
}
fill({ m: inner, x: 1 });
console.log(inner.n);
function text(o) {
    o.x = "text";
}
text({ m: { n: 1 }, x: 1 });
