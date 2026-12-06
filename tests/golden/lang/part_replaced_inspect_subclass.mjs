// check: no leaks
// The inspect hook (#2537) only in a subclass of the params' class: `console.log(q)` of a
// value typed as the base class runs it. Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
let HITS = 0;
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
function hit() { HITS += 1; junk(); }
class I2 { s         = heap("a"); }
class A2 { c     = new I2(); xs       = [new I2(), new I2()]; }
class Sub extends A2 {
  [Symbol.for("nodejs.util.inspect.custom")]()         { this.c = this.xs[0]; hit(); return "A"; }
}
function g(w    , q    ) { const x = w.c; console.log(q); junk(); return x.s.length; }
function same(w    ) { const x = w.c; console.log(w); junk(); return x.s.length; }
function t() {
  const b     = new Sub(); console.log(g(b, b));
  const f     = new Sub(); console.log(same(f));
}
t(); console.log("hits", HITS);
