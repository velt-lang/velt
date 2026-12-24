class C {
  n = 2;
  s = "a" + 1;
  go() {
    return 1;
  }
}
class C2 extends C {
  go() {
    return 9;
  }
}
class D {
  m = "d" + 1;
}
const z = null;
const zx = null;
function p(v) {
  if (v === null) {
    return "null";
  }
  return v.k === "a" ? v.x : String(v.y);
}
console.log(
  p(zx),
  p({
    k: "a",
    x: "q" + 1,
  }),
  p({
    k: "b",
    y: 3,
  }),
  p(null),
);
function up(v) {
  if (v === null) {
    return "null";
  }
  if (v == undefined) {
    return "undef";
  }
  return v.k;
}
console.log(
  up(zx),
  up({
    k: "b",
    y: 1,
  }),
);
const xs = [
  zx,
  {
    k: "b",
    y: 2,
  },
  null,
];
console.log(
  xs.filter((x) => x !== null).length,
  xs.map((x) => x?.k),
  xs.indexOf(null),
);
const v1 = zx;
console.log(v1 ?? "dflt", v1 ? "t" : "f", !v1, typeof v1);
console.log(
  [v1],
  JSON.stringify({
    v1,
  }),
  String(v1),
);
switch (true) {
  case v1 == null:
    console.log("nil");
}
class P {
  a;
  u;
  c;
  constructor(a, u, c) {
    this.a = a;
    this.u = u;
    this.c = c;
  }
}
const held = new P(z, z, z);
console.log(held, held.a === null, held.u === null, held.c === null);
held.a = new C();
held.u = new D();
held.c = new C2();
console.log(held.a.s, held.u.m, held.c.go());
held.a = z;
held.u = z;
held.c = z;
console.log(held.a === null, held.u === null, held.c === null, held);
const f = (x = z) => x === null;
console.log(f(), f(new C()));
const cb = (v) => v;
console.log(cb(z) === null, cb(new C())?.go());
const any1 = y1();
function y1() {
  return z;
}
console.log(any1 === null, any1);
