function walk(o) {
  const ks = [];
  for (const k in o) {
    ks.push(k);
  }
  return ks.join(",");
}

function showP(p) {
  console.log(Object.keys(p).join(","), walk(p), p, JSON.stringify(p));
}

function showV(v) {
  console.log(Object.keys(v).join(","), v, JSON.stringify(v));
}

function showL(l) {
  console.log(Object.keys(l).join(","), l, JSON.stringify(l), walk(l), JSON.stringify(l));
}

function p1() {
  return { a: 1, b: "x" };
}

function p2() {
  return { b: "y", a: 2 };
}

const ps = [p1(), p2(), { b: "z", a: 3 }];
for (const p of ps) {
  showP(p);
}
console.log(ps);
console.log(JSON.stringify(ps));
const h = ps[1];
console.log(Object.keys(h).join(","), walk(h), h, JSON.stringify(h));
const v1 = { x: 1, y: 2, z: 3 };
const v2 = { z: 6, x: 4, y: 5 };
showV(v1);
showV(v2);
console.log(v1.x + v2.x + v2.z);
const l = { a: 1, b: 2 };
showL(l);
l.note = "n";
showL(l);
l.note = "m";
showL(l);
delete l.note;
showL(l);
l.note = "again";
showL(l);
const m = { note: "first", b: 4, a: 3 };
showL(m);
delete m.note;
m.note = "back";
showL(m);
const la = { a: 7, b: 8 };
la.note = "through any";
console.log(Object.keys(la).join(","), la, JSON.stringify(la));
const q = JSON.parse(`{"a":5,"note":"p","b":6}`);
showL(q);
const big = {
  k1: 1, k2: 2, k3: 3, k4: 4, k5: 5, k6: 6, k7: 7, k8: 8,
  k9: 9, k10: 10, k11: 11, k12: 12, k13: 13, k14: 14, k15: 15,
};
big.last = 16;
console.log(Object.keys(big).join(","));
console.log(JSON.stringify(big));
