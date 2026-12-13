// check: no leaks
// A loop over a part of one argument whose body converts another argument holding it: the
// conversion's `toString` replaces the array. The loop holds the array, and each element, itself
// (#4579). A file of its own: other code in a program (a share, a loop by index) counts the array
// type and hides the bug. Output checked against Node.
function heap(a        )         { return a + "-".repeat(40); }
function junk()         { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length + heap("yyyyyyyyyyyyyyyyyy").length; }
class I2 { s         = heap("a"); }
class C2 { xs       = [new I2(), new I2()]; }
class A2 { o     = new C2(); toString()         { this.o.xs = [new I2()]; junk(); return "a"; } }
function S   (q   )         { const s = `${q}`; junk(); return s.length; }
function g(w    , q    )         { let n = 0; for (const x of w.xs) { S(q); junk(); n += x.s.length; } return n; }
function t()       { const a = new A2(); console.log(g(a.o, a)); }
t();
