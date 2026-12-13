// check: no leaks
// The part itself an argument (`u(w.c, q)`, `w.c.len(q)`) beside an argument holding it, where
// the callee converts the outer one and its `toString` replaces the part: the part is a share
// (#4579). Output checked against Node.
function heap(a        )         { return a + "-".repeat(40); }
function junk()         { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length + heap("yyyyyyyyyyyyyyyyyy").length; }
class I2 { s         = heap("a"); }
class C2 { c     = new I2(); xs       = [new I2(), new I2()]; n            = new I2(); }
class A2 { o     = new C2(); toString()         { this.o.c = this.o.xs[0]; this.o.n = null; junk(); return "a"; } }
function S   (q   )         { const s = `${q}`; junk(); return s.length; }
class R { s         = heap("r"); len(q    )         { S(q); junk(); return this.s.length; } }
class H { r    = new R(); toString()         { this.r = new R(); junk(); return "h"; } }
function u(x    , q    )         { S(q); junk(); return x.s.length; }
function chain(w    , q    )         { return u(w.c, q); }
function top(q    )         { return chain(q.o, q); }
function t()       {
  const a = new A2(); console.log(u(a.o.c, a));
  const b = new A2(); console.log(top(b));
  const h = new H(); console.log(h.r.len(new A2()), S(h));
  const c = new A2(); if (c.o.n !== null) { console.log(u(c.o.n, c)); }
}
t();
