// check: no leaks
// One object given twice (`f(b, b)`), where a conversion of one param replaces a part the other
// reads (#4579). Output checked against Node.
function heap(a        )         { return a + "-".repeat(40); }
function junk()         { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length + heap("yyyyyyyyyyyyyyyyyy").length; }
class I2 { s         = heap("a"); }
class C2 { t         = heap("t"); xs       = [new I2(), new I2()]; }
class A2 { o     = new C2(); toString()         { this.o = new C2(); junk(); return "a"; } }
function S   (q   )         { const s = `${q}`; junk(); return s.length; }
function u(x    , q    )         { S(q); junk(); return x.t.length; }
function g(w    , q    )         { return u(w.o, q); }
function gl(w    , q    )         { let n = 0; for (const x of w.o.xs) { S(q); junk(); n += x.s.length; } return n; }
function ge(w      , q    )         { const x = w[0].o; S(q); junk(); return x.t.length; }
function t()       {
  const a = new A2(); console.log(g(a, a));
  const b = new A2(); console.log(gl(b, b));
  const e = [new A2()]; console.log(ge(e, e[0]));
}
t();
