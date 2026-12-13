// check: no leaks
// A loop over a part of an object whose body gives the object to a call that converts it: the
// conversion's `toString` replaces the array the loop walks. The loop holds the array itself
// (#4579). A file of its own, as part_replaced_beside_loop.velt. Output checked against Node.
function heap(a        )         { return a + "-".repeat(40); }
function junk()         { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length + heap("yyyyyyyyyyyyyyyyyy").length; }
class I2 { s         = heap("a"); }
class C2 { xs       = [new I2(), new I2()]; }
class A2 { o     = new C2(); toString()         { this.o.xs = [new I2()]; junk(); return "a"; } }
function S   (q   )         { const s = `${q}`; junk(); return s.length; }
function take(x    , q    )         { S(q); junk(); return x.s.length; }
function t()       {
  const a = new A2();
  for (const x of a.o.xs) {
    console.log(take(x, a));
  }
}
t();
