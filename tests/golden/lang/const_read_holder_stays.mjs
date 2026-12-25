// The program of const_read_holder_stays.velt without its types.
class P {
  x;
  name;
  constructor(x, name){
    this.x = x;
    this.name = name;
  }
}
class Node1 {
  left;
  v;
  s;
  constructor(left, v, s){
    this.left = left;
    this.v = v;
    this.s = s;
  }
}
let g = {
  p: new P(1, "g"),
  n: 1
};
const all = [];
const kept = [];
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
function twoReads(s) {
  const p = s.p;
  churn();
  return p === s.p;
}
function fromArray(s, xs) {
  const p = s.p;
  xs.length = 0;
  xs.push(make(2));
  churn();
  return `${p?.name} ${s.n}`;
}
function fromModule(s) {
  const p = s.p;
  g = make(3);
  churn();
  return `${p?.name} ${s.n} ${g.n}`;
}
function fromField(s, o) {
  const p = s.p;
  o.s = make(4);
  churn();
  return `${p?.name} ${s.n} ${o.s.n}`;
}
function fromCell(s, swap) {
  const p = s.p;
  swap();
  churn();
  return `${p?.name} ${s.n}`;
}
function cell() {
  let s = make(5);
  const swap = ()=>{
    s = make(6);
  };
  return `${fromCell(s, swap)} ${s.n}`;
}
function keeps(s) {
  const p = s.p;
  if (p !== null) kept.push(p);
  return p?.x ?? 0;
}
function away(s) {
  const p = s.p;
  const f = ()=>`${p?.name}`;
  churn();
  return f;
}
function handsBack(s, second) {
  const p = s.p;
  if (second) return null;
  churn();
  return p;
}
function chain(o) {
  const s = o.s;
  const p = s.p;
  const q = p;
  churn();
  return `${q?.name} ${q === o.s.p}`;
}
function empty() {
  all.length = 0;
  churn();
}
function elements(xs) {
  let out = "";
  for (const s of xs){
    const p = s.p;
    empty();
    out += `${p?.name} `;
  }
  return out;
}
function popping(xs) {
  let out = "";
  while(xs.length > 0){
    const s = xs.pop();
    const p = s.p;
    churn();
    out += `${p?.name} ${s.n} `;
  }
  return out;
}
function walk(n) {
  const left = n.left;
  const v = n.v;
  const p = n.s.p;
  const deep = left === null ? "" : walk(left);
  churn();
  return `${v.name} ${p?.name} ${deep}`;
}
function replaced(ns) {
  const n = ns[0];
  const v = n.v;
  const s = n.s;
  const p = s.p;
  ns[0] = new Node1(null, new P(7, "seven"), make(7));
  churn();
  return `${v.name} ${p?.name} ${s.n} ${ns[0].v.name}`;
}
function thrown(s) {
  let seen = "";
  try {
    const p = s.p;
    seen += p?.name;
    if (churn() > 0) throw new Error(`${p?.name}!`);
  } catch (e) {
    churn();
    seen += e.message;
  }
  return seen;
}
async function later(s) {
  const p = s.p;
  await Promise.resolve();
  churn();
  return `${p?.name} ${s.n}`;
}
function* yields(s) {
  const p = s.p;
  yield `${p?.name}`;
  churn();
  yield `${p?.x} ${s.n}`;
}
async function main() {
  const s = make(10);
  const same = s;
  console.log(twoReads(s), same === s);
  const xs = [
    make(11)
  ];
  console.log(fromArray(xs[0], xs), xs[0].n);
  console.log(fromModule(g));
  const o = {
    s: make(12),
    tag: "o"
  };
  console.log(fromField(o.s, o));
  console.log(cell());
  console.log(keeps(s), keeps(make(13)), keeps(s));
  churn();
  console.log(kept.map((k)=>k.name).join(), kept[0] === kept[2]);
  console.log(away(make(14))());
  console.log(handsBack(make(15), false)?.name, handsBack(s, true), handsBack(s, false) === s.p);
  console.log(chain({
    s: make(16),
    tag: "c"
  }), chain(o));
  console.log(elements([
    make(17),
    make(18)
  ]), popping([
    make(19),
    make(20)
  ]));
  all.push(make(21));
  console.log(elements(all));
  const leaf = new Node1(null, new P(22, "leaf"), make(22));
  const tree = new Node1(leaf, new P(23, "top"), make(23));
  console.log(walk(tree));
  console.log(replaced([
    tree,
    leaf
  ]));
  console.log(thrown(s), thrown(make(24)));
  let t = make(25);
  const wait = later(t);
  t = make(26);
  churn();
  console.log(await wait, await later(make(27)), t.n);
  const it = yields(make(28));
  const first = it.next().value;
  churn();
  console.log(first, it.next().value);
}
await main();
