// check: no leaks
// A part of one argument read before a call that converts another argument holding it
// (`g(b.o, b)`): the conversion runs the class's `toString`, which replaces the part through the
// outer argument. The inner argument is a share, so the part is not read from the freed old
// value (#4579). Output checked against Node.
function heap(a        )         { return a + "-".repeat(40); }
function junk()         { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length + heap("yyyyyyyyyyyyyyyyyy").length; }
class I2 { s         = heap("a"); }
class C2 { c     = new I2(); xs       = [new I2(), new I2()]; }
class A2 { o     = new C2(); toString()         { this.o.c = this.o.xs[0]; junk(); return "a"; } }
function S   (q   )         { const s = `${q}`; junk(); return s.length; }
// A part of the inner param, then a conversion of the outer one.
function g(w    , q    )         { const x = w.c; S(q); junk(); return x.s.length; }
// Through a function that converts.
function W(q    )         { return S(q); }
function gw(w    , q    )         { const x = w.c; W(q); junk(); return x.s.length; }
// A `String()` of a type parameter.
function P   (q   )         { return String(q).length; }
function gp(w    , q    )         { const x = w.c; P(q); junk(); return x.s.length; }
// The outer param itself a type parameter.
function gt   (w    , q   )         { const x = w.c; S(q); junk(); return x.s.length; }
function t()       {
  const a = new A2(); console.log(g(a.o, a));
  const b = new A2(); console.log(gw(b.o, b));
  const c = new A2(); console.log(gp(c.o, c));
  const d = new A2(); console.log(gt(d.o, d));
}
t();
