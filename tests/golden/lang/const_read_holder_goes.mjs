// The program of const_read_holder_goes.velt without its types.
class P {
  x;
  name;
  constructor(x, name){
    this.x = x;
    this.name = name;
  }
}
let g = {
  p: new P(1, "g"),
  n: 1
};
const kept = [];
const all = [];
function make(i) {
  return {
    p: new P(i, `p${i}`),
    n: i
  };
}
function churn() {
  let t = 0;
  for(let i = 0; i < 50; i++)t += make(i).n;
  return t;
}
function replaceGlobal() {
  g = make(100);
  churn();
}
function eat(s) {
  all.push(s);
  all.pop();
  return churn();
}
function reassigned() {
  let s = make(1);
  const p = s.p;
  s = make(2);
  churn();
  return `${p?.name} ${s.p?.name}`;
}
function fromGlobal() {
  const p = g.p;
  replaceGlobal();
  return `${p?.name} ${g.p?.name}`;
}
function closure() {
  let s = make(3);
  const swap = ()=>{
    s = make(4);
  };
  const p = s.p;
  swap();
  churn();
  return `${p?.name} ${s.p?.name}`;
}
function moved() {
  const s = make(5);
  const p = s.p;
  eat(s);
  return `${p?.name}`;
}
function returned(s) {
  const p = s.p;
  return p;
}
function stored(s) {
  const p = s.p;
  if (p !== null) kept.push(p);
}
function captured() {
  const s = make(6);
  const p = s.p;
  return ()=>`${p?.name}`;
}
function deep() {
  let o = {
    s: make(7),
    tag: "a"
  };
  const q = o.s;
  const p = q.p;
  o = {
    s: make(8),
    tag: "b"
  };
  churn();
  return `${p?.name} ${q.n} ${o.s.n}`;
}
function element() {
  const xs = [
    make(9),
    make(10)
  ];
  const s = xs[0];
  const p = s.p;
  xs.length = 0;
  xs.push(make(11));
  churn();
  return `${p?.name} ${s.n}`;
}
function param(s, other) {
  const p = s.p;
  other.length = 0;
  churn();
  return `${p?.name}`;
}
function written(w) {
  const p = w.cur;
  w.cur = new P(12, "new");
  churn();
  return `${p?.name} ${w.cur?.name}`;
}
async function waits(i) {
  let s = make(i);
  const p = s.p;
  await Promise.resolve();
  s = make(i + 1);
  churn();
  await Promise.resolve();
  return `${p?.name} ${s.p?.name}`;
}
function* yields() {
  const s = make(20);
  const p = s.p;
  yield `${p?.name}`;
  churn();
  yield `${p?.x}`;
}
function loop(s) {
  let t = 0;
  for(let i = 0; i < 1000; i++){
    const p = s.p;
    if (p !== null) t += p.x;
    if (i % 100 === 0) churn();
  }
  return t;
}
function lastUse() {
  const s = make(70);
  const p = s.p;
  const n = eat(s);
  return `${n} ${p?.name}`;
}
function inOneCall() {
  const s = make(71);
  const p = s.p;
  return join(eat(s), p);
}
function join(n, p) {
  churn();
  return `${n} ${p?.name}`;
}
function fromLoop() {
  let last = null;
  for (const s of [
    make(72),
    make(73)
  ]){
    const p = s.p;
    last = p;
  }
  churn();
  return `${last?.name}`;
}
function popped() {
  const xs = [
    make(74),
    make(75)
  ];
  let out = "";
  while(xs.length > 0){
    const s = xs.pop();
    const p = s.p;
    all.push(s);
    all.length = 0;
    churn();
    out += `${p?.name} `;
  }
  return out;
}
function fromCall() {
  const p = make(76).p;
  churn();
  return `${p?.name}`;
}
function inBlock() {
  let out = null;
  {
    const s = make(77);
    const p = s.p;
    out = p;
  }
  churn();
  return `${out?.name}`;
}
function thrown() {
  let seen = null;
  try {
    const s = make(78);
    const p = s.p;
    seen = p;
    throw new Error(p?.name);
  } catch (e) {
    churn();
    return `${e.message} ${seen?.name}`;
  }
}
function nested() {
  const s = make(79);
  const p = s.p;
  const show = ()=>`${p?.name}`;
  const later = [
    show
  ];
  eat(s);
  return later[0]();
}
function twoOwners() {
  const s = make(80);
  const t = s;
  const box = {
    s
  };
  const p = t.p;
  box.s = make(81);
  churn();
  return `${p?.name} ${p === s.p} ${box.s.n}`;
}
function swapped() {
  let a = make(82);
  let b = make(83);
  const p = a.p;
  const q = b.p;
  [a, b] = [
    b,
    a
  ];
  a = make(84);
  churn();
  return `${p?.name} ${q?.name} ${b.n}`;
}
async function afterOwner() {
  const s = make(85);
  const p = s.p;
  const t = spawnless(s);
  await t;
  churn();
  return `${p?.name}`;
}
async function spawnless(s) {
  await Promise.resolve();
  return eat(s);
}
class Tree {
  left;
  v;
  constructor(left, v){
    this.left = left;
    this.v = v;
  }
  sum() {
    const l = this.left;
    const v = this.v;
    return v.x + (l === null ? 0 : l.sum());
  }
}
function partOut(i) {
  const o = {
    s: make(i),
    tag: "t"
  };
  const p = o.s.p;
  const n = eat(o.s);
  return `${p?.name} ${n} ${o.tag}`;
}
function partKept(i) {
  const t = new Tree(new Tree(null, new P(i, `l${i}`)), new P(i + 1, `v${i}`));
  const v = t.v;
  const l = t.left;
  churn();
  return ()=>`${v.name} ${l?.v.name}`;
}
function partStored(t) {
  const v = t.v;
  kept.push(v);
  return v;
}
async function main() {
  console.log(reassigned());
  console.log(fromGlobal());
  console.log(closure());
  console.log(moved());
  const s = make(30);
  const same = s;
  console.log(same === s);
  const r = returned(s);
  console.log(r === s.p, r?.name);
  stored(s);
  stored(make(31));
  churn();
  console.log(kept.map((k)=>k.name), kept[0] === s.p);
  console.log(captured()());
  console.log(deep());
  console.log(element());
  const xs = [
    make(32)
  ];
  console.log(param(xs[0], xs));
  console.log(written({
    cur: new P(13, "old")
  }));
  console.log(await waits(40), await Promise.all([
    waits(50),
    waits(60)
  ]));
  console.log([
    ...yields()
  ]);
  console.log(lastUse(), inOneCall());
  console.log(fromLoop(), popped(), fromCall(), inBlock());
  console.log(thrown(), nested(), twoOwners(), swapped());
  console.log(await afterOwner());
  console.log(partOut(86), partKept(87)(), partStored(new Tree(null, new P(88, "s"))).name);
  churn();
  console.log(kept[kept.length - 1].name);
  console.log(loop(s));
  console.log(new Tree(new Tree(null, new P(1, "a")), new P(2, "b")).sum());
}
await main();
