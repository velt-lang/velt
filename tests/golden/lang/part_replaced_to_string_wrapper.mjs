// check: no leaks
// As `part_replaced_to_string` (#2537), through a function that is not generic: `wrap(q)` calls
// `S(q)`, whose `${q}` runs a `toString` that replaces `q.c`. Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
let HITS = 0;
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
function hit() { HITS += 1; junk(); }
class I2 { s         = heap("a"); }
class A2 {
  c     = new I2(); xs       = [new I2(), new I2()];
  toString()         { this.c = this.xs[0]; hit(); return "a"; }
}
function S   (q   )         { const s = `${q}`; junk(); return s.length; }
function wrap(q    )         { return S(q); }
function g(w    , q    ) { const x = w.c; wrap(q); junk(); return x.s.length; }
function same(w    ) { const x = w.c; wrap(w); junk(); return x.s.length; }
function t() { const b = new A2(); console.log(g(b, b)); const f = new A2(); console.log(same(f)); }
t(); console.log("hits", HITS);
