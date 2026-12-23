// The Node twin of tests/golden/lang/kept_generic.velt (the same program without its types).
function keep(key) {
  return ()=>{
    console.log(key() === null);
  };
}
function keepUndefined(key) {
  return ()=>key();
}
function keepOther(key, other) {
  return ()=>key() ?? other;
}
class Source {
  first;
  all = [];
  constructor(first){
    this.first = first;
  }
  add(key) {
    this.all.push(key);
  }
  values() {
    return [
      this.first(),
      ...this.all.map((k)=>k())
    ];
  }
}
function resource(key, load) {
  return async ()=>{
    const k = key();
    if (k === null) {
      return null;
    }
    return await load(k);
  };
}
function delayed(key) {
  return ()=>key();
}
function setup(n) {
  return keep(()=>[
      "item",
      `${n[0]}`
    ]);
}
function setupUndefined(n) {
  return keepUndefined(()=>n[0]);
}
function setupNumber(n) {
  return keepOther(()=>n[1], -1);
}
function setupClass(n) {
  const s = new Source(()=>[
      n[0],
      "first"
    ]);
  s.add(()=>[
      n[1]
    ]);
  s.add(()=>null);
  s.add(()=>[
      n[0],
      n[1]
    ]);
  return s;
}
function setupAsync(n) {
  return resource(()=>[
      "item",
      `${n[0]}`
    ], async (k)=>`${k.join("/")} of ${n.length}`);
}
function setupDelayed(n) {
  return delayed(async ()=>n[0]);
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
  const f = setup([
    1
  ]);
  const u = setupUndefined([
    "u"
  ]);
  const g = setupNumber([
    4,
    5
  ]);
  const s = setupClass([
    "a",
    "b"
  ]);
  const r = setupAsync([
    7,
    8
  ]);
  const d = setupDelayed([
    9
  ]);
  overwrite(50);
  f();
  console.log(u(), g());
  console.log(s.values());
  console.log(await r());
  console.log(await d());
}
await main();
