// check: no leaks
// A part read before a function value is given a part of another param that may be the same
// object (#2537): `f(a, a)` with `KX(q.xs)` after `const x = w.xs[0]`, the same beside `this`,
// and loops over `w.v.xs` and `w[0].xs` with `KK(q.v)` and `KK(q[0])`. Each read freed memory.
// Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 { s         = heap("a"); }
class A2 {
  c     = new I2();
  xs       = [new I2(), new I2()];
  n(q    )         { const x = this.xs[0]; KX(q.xs); junk(); return x.s.length; }
}
class Bx    { v   ; constructor(v   ) { this.v = v; } }
const KK = (q    ) => { q.c = new I2(); q.c.s = heap("zzzzzzzz"); q.xs = []; junk(); };
const KX = (xs      ) => { xs.length = 0; junk(); };

function part(w    , q    ) { const x = w.xs[0]; KX(q.xs); junk(); return x.s.length; }
function boxed(w        , q        ) {
  let n = 0;
  for (const e of w.v.xs) { KK(q.v); n += e.s.length; }
  return n;
}
function listed(w      , q      ) {
  let n = 0;
  for (const e of w[0].xs) { KK(q[0]); n += e.s.length; }
  return n;
}

function t() {
  const a = new A2();
  console.log(part(a, a), a.xs.length);
  const b = new A2();
  console.log(b.n(b), b.xs.length);
  const c = new Bx(new A2());
  console.log(boxed(c, c));
  const d = [new A2()];
  console.log(listed(d, d));
}
t();
