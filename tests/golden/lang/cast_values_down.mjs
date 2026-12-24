// check: no leaks
// `e as B` of a value of a base class that is no variable: a call, a field, an element, an awaited
// value, one that may be missing; to a subclass, a generic one, a union of some (#5632). The cast
// is the same object, checked at run time.
class A {
    a = 1;
    m() {
        return this;
    }
}
class B extends A {
    b = 2;
    add(n) {
        this.b += n;
        return this.b;
    }
}
class C extends B {
    c = 3;
}
class D extends A {
    d = 4;
}
class G {
    v;
    constructor(v) {
        this.v = v;
    }
}
class H extends G {
    h = 9;
}
function g(k = 0) {
    return k ? new D() : new B();
}
function id(x) {
    return x;
}
const o = {
    x: new B(),
    y: new C(),
    z: new B(),
    arr: [[new C()]],
};
const b = o.x;
b.b = 7;
console.log(o.x.b, o.x.add(3), b.b, o.x === o.x);
o.x.b = 20;
o.x.b++;
console.log(b.b, o.y.c, o.y.c, o.z.b, o.arr[0][0].c);
async function h() {
    const r = (await Promise.resolve(g()));
    const s = (await Promise.resolve(g()));
    return `${r.b} ${s.b} ${id(g()).b} ${id(g()).b}`;
}
const n = null;
const nb = n;
const ob = o.z;
const un = o.y;
console.log(nb, ob === null ? "none" : ob.b, un?.c);
console.log(new H("q").h, (() => new H(1))().v, (() => new H(1))().h);
const x = g().m();
x.add(1);
console.log(x.b, g().b, g(1) instanceof D);
const u = [g(), g(1)].map((q) => (q instanceof B ? q.b : q.d));
console.log(u);
const s = new Set([new C()]);
console.log([...s][0].c, [...s].pop().c);
class Holder {
    cur = new C();
    get() {
        return this.cur;
    }
    c() {
        return this.cur.c + this.get().c;
    }
}
console.log(new Holder().c());
h().then((v) => {
    console.log(v);
});
const list = [new B(), new C()];
const maybe = new B();
const holder = { x: new C(), f: () => new B() };
console.log(g().b, list[0].b, maybe.b, list[1].c, holder.x.c, holder.f().b);
const m = new Map([["k", new B()]]);
console.log(m.get("k").b, m.get("k").b, list.find((y) => y instanceof C).c, list.pop().c);
async function viaAwait() {
    console.log((await Promise.resolve(g())).b);
}
viaAwait();
