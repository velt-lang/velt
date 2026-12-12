// check: no leaks
// An array, a part of one argument, given beside another argument holding it, where the callee
// converts the outer one and its `toString` replaces an element of the array: the array is a share
// (#4579). A file of its own, as part_replaced_beside_loop.velt. Output checked against Node.
function heap(a        )         { return a + "-".repeat(40); }
function junk()         { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length + heap("yyyyyyyyyyyyyyyyyy").length; }
class I2 { s         = heap("a"); }
class C2 { xs       = [new I2(), new I2()]; }
class E2 { o     = new C2(); toString()         { this.o.xs[0] = new I2(); junk(); return "e"; } }
function S   (q   )         { const s = `${q}`; junk(); return s.length; }
function ge(w      , q    )         { const x = w[0]; S(q); junk(); return x.s.length; }
function t()       { const e = new E2(); console.log(ge(e.o.xs, e)); }
t();
