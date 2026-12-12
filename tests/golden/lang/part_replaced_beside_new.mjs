// check: no leaks
// A constructor, and a method of the outer object, given a part beside the object that holds it,
// where a conversion of the object replaces the part (#4579). Output checked against Node.
function heap(a        )         { return a + "-".repeat(40); }
function junk()         { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length + heap("yyyyyyyyyyyyyyyyyy").length; }
class I2 { s         = heap("a"); }
class C2 { c     = new I2(); }
class A2 { o     = new C2(); toString()         { this.o.c = new I2(); junk(); return "a"; } }
function S   (q   )         { const s = `${q}`; junk(); return s.length; }
class K { n        ; constructor(w    , q    ) { const x = w.c; S(q); junk(); this.n = x.s.length; } }
class Q {
  o     = new C2();
  toString()         { this.o.c = new I2(); junk(); return "q"; }
  m(w    )         { const x = w.c; S(this); junk(); return x.s.length; }
}
function t()       {
  const a = new A2(); console.log(new K(a.o, a).n);
  const q = new Q(); console.log(q.m(q.o));
}
t();
