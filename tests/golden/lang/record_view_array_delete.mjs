// Node twin of tests/golden/lang/record_view_array_delete.velt: the array sealed.
const xs = Object.seal([1, 2, 3]);
const r = xs;
delete r["5"];
console.log(xs.length, r["0"]);
delete r["0"];
console.log("not reached");
