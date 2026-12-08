// check: no leaks
// A part read before a call given another param that may be the same object (#2537), or its own
// root: a generic callee that formats the param (`${q}`, `q: T`) runs the class's `toString`,
// which replaces the part. The part is shared, not read from the freed old value. A file of its
// own: other code in a program can hide the bug. Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 { s         = heap("a"); }
class A2 {
  c     = new I2(); xs       = [new I2(), new I2()];
  toString()         { this.c = this.xs[0]; junk(); return "a"; }
}
function S   (q   )         { const s = `${q}`; junk(); return s.length; }
function g(w    , q    ) { const x = w.c; S(q); junk(); return x.s.length; }
function same(w    ) { const x = w.c; S(w); junk(); return x.s.length; }
function t() { const b = new A2(); console.log(g(b, b)); const f = new A2(); console.log(same(f)); }
t();
