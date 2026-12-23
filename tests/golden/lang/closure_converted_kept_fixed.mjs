// The Node twin of tests/golden/lang/kept_fixed.velt (the same program without its types).
class List {
  all = [];
  add(k) {
    this.all.push(k);
  }
  addMaybe(k) {
    if (k !== undefined) {
      this.all.push(k);
    }
  }
}
class Doubled extends List {
  add(k) {
    this.all.push(k);
    super.add(k);
  }
}
class Pair {
  a;
  b;
  constructor(a, b){
    this.a = a;
    this.b = b;
  }
}
function names(i) {
  return [
    `a${i}`,
    `b${i}`
  ];
}
function fill(s, n) {
  s.add(()=>n[0]);
  s.addMaybe(()=>n[1]);
  s.addMaybe();
}
function pair(n) {
  return new Pair(()=>n[0], ()=>n[1]);
}
function box(n) {
  return {
    get: ()=>n[0],
    also: ()=>n[1]
  };
}
const wider = [];
function keepWider(k) {
  wider.push(k);
}
function widen(k) {
  keepWider(k);
}
function twice(n) {
  widen(()=>n[0]);
}
const kept = [];
function choose(n, first) {
  const add = (k)=>{
    kept.push(k);
  };
  add(first ? ()=>n[0] : ()=>n[1]);
  add(()=>n[1]);
}
function each(n, use) {
  use(()=>n[0]);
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
function main() {
  const list = new List();
  fill(list, names(1));
  const doubled = new Doubled();
  fill(doubled, names(2));
  const p = pair(names(3));
  const b = box(names(4));
  twice(names(5));
  choose(names(6), true);
  choose(names(7), false);
  each(names(8), (k)=>kept.push(k));
  overwrite(50);
  console.log(list.all.map((k)=>k()));
  console.log(doubled.all.map((k)=>k()));
  console.log(p.a(), p.b?.());
  console.log(b.get(), b.also?.());
  console.log(wider[0]());
  console.log(kept.map((k)=>k()));
}
main();
