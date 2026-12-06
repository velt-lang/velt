// check: no leaks
// A part read before a closure that captured another param, which may be the same object, runs
// a function value given it (#2537): `f(a, a)` with `const h = () => KK(q)` called after
// `const x = w.c`, and a closure written as the argument of a call. Each read freed memory.
// Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 { s         = heap("a"); }
class A2 { c     = new I2(); }
const KK = (q    ) => { q.c = new I2(); q.c.s = heap("zzzzzzzz"); junk(); };
function run(g            ) { g(); }

function held(w    , q    ) { const h = () => KK(q); const x = w.c; h(); junk(); return x.s.length; }
function written(w    , q    ) { const x = w.c; run(() => KK(q)); junk(); return x.s.length; }

function t() {
  const a = new A2();
  console.log(held(a, a), a.c.s.length);
  const b = new A2();
  console.log(written(b, b), b.c.s.length);
}
t();
