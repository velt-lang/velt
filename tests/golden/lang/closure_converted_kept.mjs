// The Node twin of tests/golden/lang/kept.velt (the same program without its types).
const kept = [];
const byName = new Map();
let last = null;
class Holder {
  held = null;
  hold(k) {
    this.held = k;
  }
}
class Greeter {
  who;
  constructor(who){
    this.who = who;
  }
  greet() {
    return `hi ${this.who}`;
  }
  keepsOwn() {
    keep(()=>this.who);
  }
}
function keep(k) {
  kept.push(k);
}
function keepIn(name, k) {
  byName.set(name, k);
}
function keepLast(k) {
  last = k;
}
function keepMaybe(k) {
  if (k) {
    kept.push(k);
  }
}
function returned(k) {
  return k;
}
function through(k) {
  keep(k);
}
const takers = [];
function keepTaker(k) {
  takers.push(k);
}
const voids = [];
function keepVoid(k) {
  voids.push(k);
}
const promised = [];
function keepPromised(k) {
  promised.push(k);
}
const generic = [];
function keepAny(k) {
  generic.push(k);
}
const unknowns = [];
function keepUnknown(k) {
  unknowns.push(k);
}
function make(i) {
  return [
    `v${i}`,
    `w${i}`
  ];
}
function setup(n, p, i) {
  keep(()=>n[0]);
  keep(()=>{
    return p.first;
  });
  keep(()=>i);
  keepIn("map", ()=>n[1]);
  keepLast(()=>p.first + n[0]);
  keepMaybe(()=>n[1] + n[0]);
  through(()=>`through ${n[0]}`);
  keep(i > 0 ? ()=>n[0] + "!" : ()=>i);
  keepTaker(()=>n[0]);
  keepTaker((x)=>n[0] + x);
  keepTaker((x, s)=>n[1] + x + s);
  keepUnknown(()=>n[0]);
  keepAny(()=>n[1]);
  keepPromised(async ()=>n[0]);
}
function counters() {
  let count = 0;
  keep(()=>++count);
  keepVoid(()=>{
    count += 10;
    return count;
  });
}
function overwrite(depth) {
  const a = [
    depth,
    depth + 1,
    depth + 2,
    depth + 3
  ];
  return depth === 0 ? a[0] : overwrite(depth - 1) + a[3];
}
async function main() {
  setup(make(1), {
    first: "Ada"
  }, 7);
  counters();
  new Greeter("Bo").keepsOwn();
  const g = new Greeter("Cy");
  keep(()=>g.greet());
  keep(g.greet.bind(g));
  const h = new Holder();
  const n = make(2);
  h.hold(()=>n[0]);
  const r = returned(()=>n[1]);
  overwrite(50);
  for (const k of kept){
    console.log(k());
  }
  for (const k of voids){
    k();
  }
  console.log(kept[6]());
  console.log(byName.get("map")?.(), last?.(), h.held?.(), r());
  for (const k of takers){
    console.log(k(3, "s"));
  }
  for (const k of unknowns){
    console.log(k());
  }
  for (const k of generic){
    console.log(k());
  }
  for (const k of promised){
    console.log(await k());
  }
  const m = make(3);
  await new Promise((done)=>{
    const late = (k)=>{
      setTimeout(()=>{
        console.log("timer", k());
        done();
      }, 1);
    };
    late(()=>m[0]);
  });
  const chosen = await Promise.resolve(1).then(()=>m[1]);
  console.log(chosen);
}
await main();
