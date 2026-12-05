// check: no leaks
// A part read before a call given another param that may be the same object (#2537): a call that
// replaces nothing on the way to the part leaves it where it is, and the part shows what it
// wrote: numbers (`touch`), a method writing a number (`touchM`), a string below the part
// (`touchS`). One that replaces the part, or something above it, replaces it as before: directly
// or through a function it calls (`touchThen`, `bumpThen`), through a method (`touchR`), or a
// string read as the part (`strS`), or a part replaced with no object made on the way (`swap`,
// `touchC`), also four calls down (`e1`, `d1`). Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 {
  s         = heap("a");
  n         = 1;
  bump()       { this.n += 1; }
}
class A2 {
  c     = new I2();
  xs       = [new I2(), new I2()];
  reset()       { this.c = new I2(); this.c.s = heap("rr"); junk(); }
  setC(c    )       { this.c = c; }
}
const KK = (q    ) => { q.c = new I2(); q.c.s = heap("zzzzzzzz"); q.xs = []; junk(); };
const touch = (q    ) => { q.c.n += 1; q.xs[0].n = q.c.n * 2; };
const touchThen = (q    ) => { q.c.n += 1; KK(q); };
const bump = (q    ) => { touch(q); q.c.n += 10; };
const bumpThen = (q    ) => { touch(q); touchThen(q); };
const touchM = (q    ) => { q.c.bump(); };
const touchS = (q    ) => { q.c.s = heap("bbb"); junk(); };
const touchR = (q    ) => { q.reset(); };
const swap = (q    ) => { q.c = q.xs[1]; };
const touchC = (q    ) => { q.setC(q.xs[0]); };

function part(w    , q    ) { const x = w.c; touch(q); bump(q); junk(); return x.n + x.s.length; }
function loop(w    , q    ) {
  let n = 0;
  for (const e of w.xs) { touch(q); n += e.n + e.s.length; }
  return n;
}
function replaced(w    , q    ) { const x = w.c; touchThen(q); junk(); return x.n + x.s.length; }
function nested(w    , q    ) { const x = w.c; bumpThen(q); junk(); return x.n + x.s.length; }
function method(w    , q    ) { const x = w.c; touchM(q); junk(); return x.n + x.s.length; }
function below(w    , q    ) { const x = w.c; touchS(q); junk(); return x.s.length; }
function loopBelow(w    , q    ) {
  let n = 0;
  for (const e of w.xs) { touchS(q); n += e.s.length; }
  return n;
}
function str(w    , q    ) { const x = w.c.s; touchS(q); junk(); return x.length; }
function reset(w    , q    ) { const x = w.c; touchR(q); junk(); return x.s.length; }
const e4 = (q    ) => { q.c = q.xs[1]; };
const e3 = (q    ) => { e4(q); };
const e2 = (q    ) => { e3(q); };
const e1 = (q    ) => { e2(q); };
function chainUp(w    , q    ) { const x = w.c; e1(q); junk(); return x.n + x.s.length; }
function chainDown(w    , q    ) { const x = w.c; d1(q); junk(); return x.n + x.s.length; }
const d1 = (q    ) => { d2(q); };
const d2 = (q    ) => { d3(q); };
const d3 = (q    ) => { d4(q); };
const d4 = (q    ) => { q.c = q.xs[0]; };
function swapped(w    , q    ) { const x = w.c; swap(q); junk(); return x.n + x.s.length; }
function setOwn(w    , q    ) { const x = w.c; touchC(q); junk(); return x.n + x.s.length; }

function t() {
  const a = new A2();
  console.log(part(a, a), a.c.n);
  console.log(loop(a, a), a.xs[0].n);
  const b = new A2();
  console.log(replaced(b, b), b.c.n);
  const c = new A2();
  console.log(nested(c, c), c.c.n);
  const d = new A2();
  console.log(method(d, d), below(d, d), loopBelow(d, d), d.c.s.length);
  const e = new A2();
  console.log(str(e, e), e.c.s.length);
  const f = new A2();
  console.log(reset(f, f), f.c.s.length);
  const g = new A2();
  const h = new A2();
  console.log(swapped(g, g), g.c === g.xs[1], setOwn(h, h), h.c === h.xs[0]);
  const k = new A2();
  const m = new A2();
  console.log(chainUp(k, k), k.c === k.xs[1], chainDown(m, m), m.c === m.xs[0]);
}
t();
