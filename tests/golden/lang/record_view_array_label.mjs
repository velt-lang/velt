// Node twin of tests/golden/lang/record_view_array_label.velt: the array sealed.
const z = Object.seal([1, 2]);
const rz = z;
rz["0"] = 9;
console.log(z[0], rz["0"]);
rz.label = "l";
console.log("not reached");
