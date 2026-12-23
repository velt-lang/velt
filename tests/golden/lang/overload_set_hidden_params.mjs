// A function whose type names fewer parameters than it takes, converted to an overload set, gets the
// arguments of the signature it is called through, as in Node; so does one converted from another
// set whose signature is shorter.
function f(a, b) { return a + ":" + b; }
const g = f;
const h = g;
console.log(h(3, "y"));
console.log((g)(1, "x"), (g)(2));
const an = (a, b) => a + "/" + b;
console.log((an)(1, "k"), (an)(2, "m"), (an)("s"));
const s4 = ((a, b) => a + "|" + b);
const q = s4;
console.log(q("a", 5), q(1, "b"));
const w = s4;
console.log(w("a", 5), w(1, "b"));
function f5(a, b) { return typeof a + ":" + b; }
const g5 = f5;
const s5 = g5;
console.log(s5({ a: 1 }, "x"), s5("q"));
