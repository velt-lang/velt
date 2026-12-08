// check: no leaks
// A method chosen at run time called on a part of its argument, which it replaces (#2537):
// `a.y.len(a)` with `len` an override, or an interface method, that replaces `a.y` through a
// function value while `this` is the old `a.y`. Each read freed memory. Output checked against
// Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }

class Y { s         = heap("y"); len(a   )         { RZ(a); junk(); return this.s.length; } }
class Y2 extends Y {          len(a   )         { RZ(a); junk(); return this.s.length; } }
class Z { y    = new Y2(); }
const RZ = (a   ) => { a.y = new Y(); a.y.s = heap("q"); junk(); };

                                  
class V              { s         = heap("v"); len(a   )         { RW(a); junk(); return this.s.length; } }
class W { y    = new V(); }
const RW = (a   ) => { a.y = new V(); junk(); };

function t() {
  const a = new Z();
  console.log(a.y.len(a), a.y.s.length);
  const b = new W();
  console.log(b.y.len(b));
}
t();
