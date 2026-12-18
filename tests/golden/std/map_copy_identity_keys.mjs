class B {
  constructor(n) {
    this.n = n;
  }
}
class A {
  constructor() {
    this.tags = new Set();
  }
}
function found(s) {
  let f = 0;
  for (const x of s) {
    if (s.has(x)) f++;
  }
  return f;
}
async function inTask(s) {
  return found(structuredClone(s));
}
async function mapTask(m) {
  let f = 0;
  for (const [k, v] of m) {
    if (m.has(k) && m.get(k) === v) f++;
  }
  return f;
}
class Holder {
  constructor() {
    this.s = new Set();
  }
}
async function holderTask(h) {
  return found(h.s);
}
async function moved(b1, b2) {
  console.log("moved set", await inTask(new Set([b1, b2])));
  const bs = [];
  const m = new Map();
  for (let i = 0; i < 40; i++) {
    const b = new B(i);
    bs.push(b);
    m.set(b, i % 3 == 0 ? null : i);
  }
  for (let i = 0; i < 40; i += 4) {
    m.delete(bs[i]);
  }
  console.log("moved map", await mapTask(structuredClone(m)), bs.length);
  const h = new Holder();
  h.s.add(b1);
  h.s.add(b2);
  console.log("moved field", await holderTask(structuredClone(h)));
  console.log("channel", found(structuredClone(new Set([b1, b2]))));
  console.log("mutex", found(structuredClone(new Set([b1, b2]))));
  console.log("shared", found(structuredClone(new Set([b1, b2]))));
}
async function main() {
  const b1 = new B(1);
  const b2 = new B(2);
  const s = new Set([b1, b2]);
  const s2 = structuredClone(s);
  console.log("set", found(s2), s2.size, s2.has(b1));
  const m = new Map([
    [b1, 1],
    [b2, 2],
  ]);
  const m2 = structuredClone(m);
  let mf = 0;
  for (const [k, v] of m2) {
    if (m2.get(k) === v) mf++;
  }
  console.log("map", mf, m2.size, m2.has(b1));
  const a = new A();
  const other = new A();
  a.tags.add(a);
  a.tags.add(other);
  const c = structuredClone(a);
  let co = null;
  for (const t of c.tags) {
    if (t !== c) co = t;
  }
  console.log("cycle", c.tags.has(c), co !== null && c.tags.has(co), c.tags.has(a), c.tags.size);
  const keep = s;
  console.log("task", await inTask(s), keep.size);
  await moved(b1, b2);
}
await main();
