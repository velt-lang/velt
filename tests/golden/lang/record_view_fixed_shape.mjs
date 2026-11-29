// The Node twin of record_view_fixed_shape.velt.
class P {
    name = "pen";
    n = 1;
    opt;
}
const x = new P();
const r = x;
r.name = "through";
r.opt = 5;
console.log(x.name, x.opt, Object.keys(r).join(","));
r.extra = "e";
console.log(r.extra, Object.keys(r).join(","), "extra" in r, JSON.stringify(r));
const y = new P();
const ry = y;
delete ry.missing;
console.log(Object.keys(ry).join(","));
delete ry.name;
console.log("name" in ry, Object.keys(ry).join(","));
const z = [1, 2];
const rz = z;
rz["0"] = 9;
console.log(z[0], rz["0"]);
rz.label = "l";
console.log(rz.label, Object.keys(rz).join(","));
const w = new P();
const rw = w;
const back = Object.assign(rw, { name: "assigned" });
console.log(w.name, rw.name, back === rw);
const plain = {};
const lit = plain;
lit.k = 1;
console.log(Object.keys(lit).join(","), lit.k);
const none = {};
const spread = none;
Object.assign(spread, { s: 1, t: 2 });
console.log(spread.s, spread.t, Object.keys(spread).join(","));
