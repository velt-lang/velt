// check: no leaks
// As `part_replaced_to_string_wrapper` (#2537), through an interface method whose implementation
// calls the generic `S`. Output checked against Node.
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
                                    
class F1               { fmt(a    )         { return S(a); } }
const fm     = new F1();
function g(w    , q    ) { const x = w.c; fm.fmt(q); junk(); return x.s.length; }
function same(w    ) { const x = w.c; fm.fmt(w); junk(); return x.s.length; }
function t() { const b = new A2(); console.log(g(b, b)); const f = new A2(); console.log(same(f)); }
t(); console.log("hits", HITS);
