// check: no leaks
// A method called on a part of an object while a closure argument converts the object: the
// conversion's `toString` replaces the part the method walks (`b.o.xs.forEach((x) => S(b))`).
// The receiver is a share (#4579). Output checked against Node.
function heap(a        )         { return a + "-".repeat(40); }
function junk()         { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length + heap("yyyyyyyyyyyyyyyyyy").length; }
class I2 { s         = heap("a"); }
class C2 { xs       = [new I2(), new I2()]; }
class A2 { o     = new C2(); toString()         { this.o.xs = [new I2()]; junk(); return "a"; } }
function S   (q   )         { const s = `${q}`; junk(); return s.length; }
class Q {
  o     = new C2();
  toString()         { this.o.xs = []; return "q"; }
  run()         { let n = 0; this.o.xs.forEach((x) => { S(this); junk(); n += x.s.length; }); return n; }
}
function t()       {
  const a = new A2(); let n = 0; a.o.xs.forEach((x) => { S(a); junk(); n += x.s.length; }); console.log(n);
  const b = new A2(); console.log(b.o.xs.map((x) => { S(b); junk(); return x.s.length; }).join());
  console.log(new Q().run());
}
t();
