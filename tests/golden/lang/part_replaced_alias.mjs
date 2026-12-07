// check: no leaks
// A part read before a call that replaces its owner through another name (#2537): the owner
// passed as two params (`f(a, a)`), or as `this` and a param (`a.m(a)`). Each read freed memory.
// Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 { s         = heap("a"); }
class A2 {
  c     = new I2();
  xs       = [new I2(), new I2()];
  m(q    )         { const x = this.c; KK(q); junk(); return x.s.length; }
}
const KK = (q    ) => { q.c = new I2(); q.c.s = heap("zzzzzzzz"); q.xs = []; junk(); };

// A part of one param, then a call that replaces it through the other.
function part(w    , q    ) { const x = w.c; KK(q); junk(); return x.s.length; }
// Two different objects: nothing is replaced under the read.
function apart(w    , q    ) { const x = w.c; KK(q); junk(); return x.s.length + q.c.s.length; }

function t() {
  const a = new A2();
  console.log(part(a, a), a.c.s.length);
  const c = new A2();
  console.log(c.m(c), c.c.s.length);
  console.log(apart(new A2(), new A2()));
}
t();
