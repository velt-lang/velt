// check: no leaks
// As `part_replaced_to_string_known` (#2537), with the `${q}` in a constructor it runs:
// the callee runs code not known here and may replace anything below `q`.
// Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 { s         = heap("a"); }
class A2 {
  c     = new I2(); xs       = [new I2(), new I2()];
  toString()         { this.c = this.xs[0]; junk(); return "a"; }
}
class Box    { n        ; constructor(q   ) { this.n = `${q}`.length; } }
function S   (q   )         { return new Box(q).n; }
function g(w    , q    ) { const x = w.c; S(q); junk(); return x.s.length; }
function same(w    ) { const x = w.c; S(w); junk(); return x.s.length; }
function t() { const b = new A2(); console.log(g(b, b)); const f = new A2(); console.log(same(f)); }
t();
