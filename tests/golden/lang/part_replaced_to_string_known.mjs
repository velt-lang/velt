// check: no leaks
// As `part_replaced_to_string` (#2537), with a callee that calls nothing else: what it replaces
// is known, and its `${q}` (a conversion that runs `toString`) may replace anything below `q`.
// Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 { s         = heap("a"); }
class A2 {
  c     = new I2(); xs       = [new I2(), new I2()];
  toString()         { this.c = this.xs[0]; junk(); return "a"; }
}
function S   (q   )         { const s = `${q}`; return s.length; }
function g(w    , q    ) { const x = w.c; S(q); junk(); return x.s.length; }
function same(w    ) { const x = w.c; S(w); junk(); return x.s.length; }
function t() { const b = new A2(); console.log(g(b, b)); const f = new A2(); console.log(same(f)); }
t();
