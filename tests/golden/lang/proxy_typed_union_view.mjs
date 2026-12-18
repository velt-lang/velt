// Node twin of proxy_typed_union_view.velt.

class C {
  n = 2;
}

const pt = new Proxy({ n: 1 }, {});
const m = [pt];
const v1 = m;
const v2 = m;
const v3 = m;
const v4 = m;
console.log(v1[0] === pt, v2[0] === pt, v3[0] === pt, v4[0] === pt, v1[0].n);
console.log(v1.indexOf(pt), v1.includes(pt));

const c = new Proxy(new C(), {});
const cs = [c];
const w1 = cs;
console.log(w1[0] === c, w1.indexOf(c), w1[0].n);

const plain = { n: 3 };
const pm = [plain];
const pv = pm;
console.log(pv[0] === plain);

const a = c;
console.log(a instanceof C);
const u = a;
console.log(u === c, typeof u === "string" ? 0 : u.n);
const x = a;
console.log(x === c);

const kb = new Proxy({ kind: "b", y: "yy" }, {});
const kbs = [kb];
const kv = kbs;
const ke = kv[0];
if (ke.kind === "a") {
  console.log("a", ke.x);
} else {
  console.log("b", ke.y, ke === kb);
}
console.log(kv.indexOf(kb), kv.includes(kb));

const ob = new Proxy({ b: "bee" }, {});
const obs = [ob];
const ov = obs;
const oe = ov[0];
console.log("b" in oe, "a" in oe, oe === ob);

class Box {
  v;
  constructor(v) {
    this.v = v;
  }
}
const pbox = new Proxy(new Box(7), {});
const boxes = [pbox];
const bv = boxes;
const be = bv[0];
console.log(typeof be === "string" ? be : be.v, be === pbox, bv.indexOf(pbox));

const rawb = { kind: "b", x: 5, y: "wide" };
const kb2 = new Proxy(rawb, {});
const kbs2 = [kb2];
const kv2 = kbs2;
const ke2 = kv2[0];
console.log(ke2.kind, ke2 === kb2, kv2.indexOf(kb2));
const rawo = { b: "wider", z: 1 };
const ob2 = new Proxy(rawo, {});
const obs2 = [ob2];
const ov2 = obs2;
const oe2 = ov2[0];
console.log("b" in oe2 ? oe2.b : "a", oe2 === ob2);
