// Node twin of tests/golden/lang/record_view_array_end.velt: the arrays sealed (`pop` on a sealed
// array throws, so the shorter array is sealed after its pop).
const xs = Object.seal([1, 2]);
const r = xs;
r["1"] = 20;
console.log(xs[1], r["1"]);
const ys = [1, 2];
const s = ys;
s["1"] = 3;
console.log(ys[1]);
ys.pop();
Object.seal(ys);
s["1"] = 4;
console.log("not reached");
