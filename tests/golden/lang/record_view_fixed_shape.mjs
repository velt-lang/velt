// The Node twin of record_view_fixed_shape.velt: the class instances and the array sealed, as a
// Velt value of a fixed shape is.
class P {
  name = "pen";
  n = 1;
  opt;
}
const x = Object.seal(new P());
const r = x;
r.name = "through";
r.opt = 5;
console.log(x.name, x.opt, Object.keys(r).join(","), JSON.stringify(r));
const y = Object.seal(new P());
const ry = y;
delete ry.missing;
console.log(Object.keys(ry).join(","));
const z = Object.seal([1, 2]);
const rz = z;
rz["0"] = 9;
rz.length = 2;
console.log(z[0], rz["0"], Object.keys(rz).join(","));
const w = Object.seal(new P());
const rw = w;
const back = Object.assign(rw, { name: "assigned" });
console.log(w.name, rw.name, back === rw);
const rec = { a: 1 };
const open = rec;
open.k = 2;
delete open.a;
Object.assign(open, { s: 3 });
console.log(Object.keys(rec).join(","), JSON.stringify(rec));
