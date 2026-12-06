// check: no leaks
// As `part_replaced_to_string` (#2537), with `JSON.stringify(q)` running the `toJSON` of an
// object below `q`, which replaces its part `c`. Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 { s         = heap("a"); }
class In {
  c     = new I2(); xs       = [new I2(), new I2()];
  toJSON()         { this.c = this.xs[0]; junk(); return "a"; }
}
class A3 { inner     = new In(); }
function S   (q   )         { return JSON.stringify(q).length; }
function same(w    ) { const x = w.inner.c; S(w); junk(); return x.s.length; }
function t() { const f = new A3(); console.log(same(f)); }
t();
