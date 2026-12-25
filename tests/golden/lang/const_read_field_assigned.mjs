// The program of const_read_field_assigned.velt without its types.
class P {
  x;
  name;
  constructor(x, name){
    this.x = x;
    this.name = name;
  }
}
class Holder {
  p;
  constructor(i){
    this.p = make(i);
  }
  set(i) {
    this.p = make(i);
  }
  get next() {
    this.set(this.p.x + 1);
    return this.p.x;
  }
  set value(i) {
    this.p = make(i);
  }
}
class Quiet extends Holder {
  set(i) {
    churn(i);
  }
}
class Loud {
  constructor(s){
    s.p = make(50);
  }
}
function make(i) {
  return new P(i, `p${i}`);
}
function churn(n = 40) {
  let t = 0;
  for(let i = 0; i < n; i++)t += make(i).x;
  return t;
}
function put(s, i) {
  s.p = make(i);
}
function putLater(s, i) {
  if (i > 0) put(s, i);
}
function direct(s) {
  const p = s.p;
  s.p = make(2);
  churn();
  return `${p?.name} ${s.p?.name}`;
}
function called(s) {
  const p = s.p;
  putLater(s, 3);
  churn();
  return `${p?.name} ${s.p?.name}`;
}
function through(s, run) {
  const p = s.p;
  run();
  churn();
  return `${p?.name} ${s.p?.name}`;
}
function virtual(h) {
  const p = h.p;
  h.set(5);
  churn();
  return `${p.name} ${h.p.name}`;
}
function accessors(h) {
  const p = h.p;
  const n = h.next;
  const q = h.p;
  h.value = 70;
  churn();
  return `${p.name} ${n} ${q.name} ${h.p.name}`;
}
function constructed(s) {
  const p = s.p;
  const l = new Loud(s);
  churn();
  return `${p?.name} ${s.p?.name} ${l !== null}`;
}
function emptied(s) {
  const p = s.p;
  s.p = null;
  churn();
  return `${p?.name} ${s.p}`;
}
function swapped(s, t) {
  const p = s.p;
  const q = t.p;
  [s.p, t.p] = [
    t.p,
    make(8)
  ];
  churn();
  return `${p?.name} ${q?.name} ${s.p?.name} ${t.p?.name}`;
}
function assigned(s) {
  const p = s.p;
  Object.assign(s, {
    p: make(9)
  });
  churn();
  return `${p?.name} ${s.p?.name}`;
}
function inLoop(s) {
  let out = "";
  for(let i = 0; i < 4; i++){
    const p = s.p;
    out += `${p?.name} `;
    if (i % 2 === 0) s.p = make(20 + i);
    churn();
    out += `${p?.name} `;
  }
  return out;
}
function inBranch(s, b) {
  const p = s.p;
  const n = b ? (put(s, 30), churn()) : 0;
  return `${p?.name} ${n} ${s.p?.name}`;
}
function inFinally(s) {
  const p = s.p;
  try {
    if (s.n > 0) throw new Error("x");
  } catch  {
    churn();
  } finally{
    s.p = make(31);
    churn();
  }
  return `${p?.name} ${s.p?.name}`;
}
function inside(h) {
  const p = h.s.p;
  h.s = {
    p: make(32),
    n: 1
  };
  churn();
  return `${p?.name} ${h.s.p?.name}`;
}
async function awaited(s, go) {
  const p = s.p;
  await go;
  churn();
  return `${p?.name} ${s.p?.name}`;
}
function* yielded(s) {
  const p = s.p;
  yield `${p?.name}`;
  churn();
  yield `${p?.name} ${s.p?.name}`;
}
function untouched(s) {
  let out = "";
  for(let i = 0; i < 3; i++){
    s.p = make(40 + i);
    churn();
    const p = s.p;
    if (p !== null) out += `${p.x + s.n} ${p === s.p} `;
  }
  return out;
}
function other(s, t) {
  s.p = make(45);
  const p = s.p;
  t.q = make(46);
  const n = churn();
  return `${p?.name} ${n} ${t.q?.name}`;
}
async function main() {
  const s = {
    p: make(1),
    n: 1
  };
  const same = s;
  console.log(direct(s), called(s));
  console.log(through(s, ()=>{
    s.p = make(4);
  }), through(s, ()=>put(same, 6)));
  const h = new Holder(10);
  const h2 = h;
  console.log(virtual(h), virtual(new Quiet(11)), accessors(h), h === h2);
  console.log(constructed(s), emptied({
    p: make(7),
    n: 1
  }));
  const t = {
    p: make(12),
    n: 2
  };
  console.log(swapped(s, t), assigned(s));
  console.log(inLoop(s), inBranch(s, true), inBranch(s, false), inFinally(s));
  console.log(inside({
    s: same
  }), s.p?.name);
  let go = ()=>{};
  const gate = new Promise((r)=>{
    go = r;
  });
  const waiting = awaited(s, gate);
  s.p = make(33);
  churn();
  go();
  console.log(await waiting);
  const it = yielded(s);
  const first = it.next().value;
  put(s, 34);
  churn();
  console.log(first, it.next().value);
  console.log(untouched(s), other(s, {
    q: null
  }), s === same, s.p === same.p);
}
await main();
