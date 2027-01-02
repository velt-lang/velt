"use strict";
function take(f) { return f.g(); }
function of(x) { return typeof x === "string" ? x + "!" : null; }
function both(a, f) { console.log(f(a)); }
both("s", (x) => take({ g: () => of(x) }));
both(5, (x) => take({ g: () => of(x) }));
function tail(f, a) { console.log(f(a)); }
tail((x) => take({ g: () => of(x) }), 5);
tail((x) => take({ g: () => of(x) }), "t");
function use(t, a) { return a.x(t); }
function ov(f, a) { console.log(f(a)); }
ov((x) => use(x, { x: (u) => of(u) }), 7);
ov((x) => use(x, { x: (u) => use(u, { x: (w) => of(w) }) }), 7);
class A {
    a() { return "a"; }
    v() { return "av"; }
}
class B {
    b() { return "b"; }
    v() { return null; }
}
function go(h) { console.log(h.k === "a" ? h.f(h.v) : h.f(h.v)); }
go({ k: "b", f: (x) => take({ g: () => x.v() }), v: new B() });
go({ k: "a", f: (x) => take({ g: () => x.v() }), v: new A() });
function pick(a, k) { console.log(a(k)); }
pick((x) => take({ g: () => x.v() }), new B());
pick((x) => take({ g: () => x.v() }), new A());
