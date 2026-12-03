function show(o) {
  console.log(Object.keys(o).join(","));
  const ks = [];
  for (const k in o) {
    ks.push(k);
  }
  console.log(ks.join(","));
  console.log(o);
}

// One literal, the keys out of the declared order.
const a = { y: "2", x: null };
show(a);

// Literals in two functions that agree on one order.
function make(n) {
  return { name: "p" + n, id: n, tags: ["t"] };
}
function makeShort(n) {
  return { name: "q" + n, id: n, tags: [] };
}
show(make(1));
show(makeShort(2));

// An optional key written in some literals only, after the others.
function opt(withNote) {
  return withNote ? { b: 1, a: 2, note: "n" } : { b: 3, a: 4 };
}
show(opt(true));
show(opt(false));

// Array-index keys come first in any order.
const n = { z: 1, 10: "ten", 2: "two" };
show(n);

// A spread lists the keys it takes in its source's order.
const s = { ...a };
console.log(Object.keys(s).join(","));
console.log(s);
const t = { ...a, w: 1 };
console.log(Object.keys(t).join(","));
console.log(t);

// A value held as `any` lists the literal's order too.
const h = a;
console.log(JSON.stringify(h));
console.log(Object.keys(h).join(","), h);

// An unannotated literal keeps its own order beside literals of an interface of its fields.
function pair() {
  return { b: 2, a: 1 };
}
function duo() {
  return { d: 2, c: 1 };
}
function early() {
  return { c: 1, b: 2, a: 3 };
}
console.log(pair().a + duo().c + early().a);
const y = { a: 1, b: 2 };
console.log(Object.keys(y).join(","), y);
console.log(Object.keys(y).join(","));
function asPair() {
  const y = { a: 5, b: 6 };
  return y;
}
console.log(Object.keys(asPair()).join(","));
const ys = [];
ys.push(y);
console.log(Object.keys(ys[0]).join(","));
const ya = y;
console.log(Object.keys(ya).join(","), ya);
console.log(Object.keys(y).join(","));
const yt = y;
console.log(Object.keys(yt).join(","));
const z = { c: 1, d: 2 };
console.log(Object.keys(z).join(","), z);

// An optional key assigned after creation goes last.
const late = { c: 4, a: 5 };
console.log(Object.keys(late).join(","));
late.b = 6;
console.log(Object.keys(late).join(","), late);

// An unannotated spread literal whose keys are all written keeps its own order.
class MN {
  m = 1;
  n = 2;
}
function spreadNM() {
  return { n: 2, m: 1 };
}
const e = {};
const v = { m: 1, n: 2, ...e };
const w = { ...new MN() };
console.log(spreadNM().m);
console.log(Object.keys(v).join(","), v);
console.log(Object.keys(w).join(","), w);
const ws = [v, w];
console.log(ws);
console.log(JSON.stringify(v));
