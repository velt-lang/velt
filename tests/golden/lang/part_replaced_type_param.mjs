// check: no leaks
// A part read before a call that replaces its owner through another param of a type parameter
// (#2537): `f(a, a)` with `q: T`, `T extends A2`, and the generic method `a.m(a)`. Each read freed
// memory. Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 { s         = heap("a"); }
class A2 {
  c     = new I2();
  m              (q   )         { const x = this.c; KK(q); junk(); return x.s.length; }
}
const KK = (q    ) => { q.c = new I2(); q.c.s = heap("zzzzzzzz"); junk(); };

function part              (w    , q   ) { const x = w.c; KK(q); junk(); return x.s.length; }

function t() {
  const a = new A2();
  console.log(part(a, a), a.c.s.length);
  const b = new A2();
  console.log(b.m(b), b.c.s.length);
}
t();
