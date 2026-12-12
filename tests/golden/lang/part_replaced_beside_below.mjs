// check: no leaks
// The hook that replaces the part is below the outer argument (a field's object, an element, a
// generic class's type argument, a subclass's override), or on the part's own object read
// through the outer one (#4579). Output checked against Node.
function heap(a        )         { return a + "-".repeat(40); }
function junk()         { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length + heap("yyyyyyyyyyyyyyyyyy").length; }
class I2 { s         = heap("a"); }
class C2 { c     = new I2(); }
class D { w     = new C2(); }
class Two { d    = new D(); toString()         { this.d.w.c = new I2(); junk(); return "two"; } }
class Deep { d       = [new C2()]; toString()         { this.d[0].c = new I2(); junk(); return "deep"; } }
class V    { v   ; constructor(v   ) { this.v = v; } }
class Gen { d        = new V    (new I2()); toString()         { this.d.v = new I2(); junk(); return "gen"; } }
class Base { o     = new C2(); }
class Sub extends Base { toString()         { this.o.c = new I2(); junk(); return "sub"; } }
class Hooked { c     = new I2(); toString()         { this.c = new I2(); junk(); return "h"; } }
class Holder { h         = new Hooked(); }
function S   (q   )         { const s = `${q}`; junk(); return s.length; }
function two(w   , q     )         { const x = w.w.c; S(q); junk(); return x.s.length; }
function deep(w      , q      )         { const x = w[0].c; S(q); junk(); return x.s.length; }
function gen(w       , q     )         { const x = w.v; S(q); junk(); return x.s.length; }
function sub(w    , q      )         { const x = w.c; S(q); junk(); return x.s.length; }
function rev(w        , q        )         { const x = q.h.c; S(w); junk(); return x.s.length; }
function t()       {
  const a = new Two(); console.log(two(a.d, a));
  const b = new Deep(); console.log(deep(b.d, b));
  const c = new Gen(); console.log(gen(c.d, c));
  const d = new Sub(); console.log(sub(d.o, d));
  const e = new Holder(); console.log(rev(e.h, e));
}
t();
