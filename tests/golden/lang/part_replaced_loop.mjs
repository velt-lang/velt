// check: no leaks
// A loop over a param's array, then a call in the body that empties it through another name
// (#2537): the owner passed as two params (`f(a, a)`), or as `this` and a param (`a.n(a)`). The
// loop read freed memory. Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class I2 { s         = heap("a"); }
class A2 {
  xs       = [new I2(), new I2()];
  n(q    )         {
    let k = 0;
    for (const e of this.xs) { KK(q); junk(); k += e.s.length; }
    return k;
  }
}
const KK = (q    ) => { q.xs = []; junk(); };

function each(w    , q    ) {
  let n = 0;
  for (const e of w.xs) { KK(q); junk(); n += e.s.length; }
  return n;
}

function t() {
  const b = new A2();
  console.log(each(b, b), b.xs.length);
  const d = new A2();
  console.log(d.n(d), d.xs.length);
}
t();
