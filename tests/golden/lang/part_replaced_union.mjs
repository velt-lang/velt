// check: no leaks
// A part read before a call that replaces its owner through another param typed as a union of
// classes (#2537): `f(a, a)` with `q: A2 | B2`. The read, and the loop over the part, read freed
// memory. Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 { s         = heap("a"); }
class A2 { c     = new I2(); xs       = [new I2(), new I2()]; }
class B2 { n         = 1; }
const KK = (q    ) => { q.c = new I2(); q.c.s = heap("zzzzzzzz"); q.xs = []; junk(); };

function part(w    , q         ) { const x = w.c; if (q instanceof A2) KK(q); junk(); return x.s.length; }
function loop(w    , q         ) {
  let n = 0;
  for (const e of w.xs) { if (q instanceof A2) KK(q); n += e.s.length; }
  return n;
}

function t() {
  const a = new A2();
  console.log(part(a, a), a.c.s.length);
  const b = new A2();
  console.log(loop(new A2(), new B2()), loop(b, b));
}
t();
