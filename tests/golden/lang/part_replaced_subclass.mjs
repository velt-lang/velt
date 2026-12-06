// check: no leaks
// A part read before a call that replaces its owner through another param of a related class
// (#2537): `f(s, s)` with `w: S2, q: A2` or `w: A2, q: S2`, `S2` extending `A2`. Each read freed
// memory. Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 { s         = heap("a"); }
class A2 { c     = new I2(); }
class S2 extends A2 {}
const KK = (q    ) => { q.c = new I2(); q.c.s = heap("zzzzzzzz"); junk(); };
const KS = (q    ) => { q.c = new I2(); q.c.s = heap("zzzzzzzz"); junk(); };

function sub(w    , q    ) { const x = w.c; KK(q); junk(); return x.s.length; }
function base(w    , q    ) { const x = w.c; KS(q); junk(); return x.s.length; }

function t() {
  const a = new S2();
  console.log(sub(a, a), a.c.s.length);
  const b = new S2();
  console.log(base(b, b), b.c.s.length);
}
t();
