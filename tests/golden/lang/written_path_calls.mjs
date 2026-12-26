// Node twin of written_path_calls.velt.
class Item {
  list = undefined;
  counts = null;
  key = null;
  id = 1;
  get wiped() {
    this.key = null;
    return 1;
  }
}
class Holder {
  item = null;
}
const seen = new Proxy(new Item(), {});
console.log(seen.id);
function pushed(x) {
  x.item ??= new Item();
  x.item.list ??= [];
  x.item.list.push("a");
  x.item.list[0] = "b";
  return x.item.list;
}
function counted(x, name) {
  x.item ??= new Item();
  x.item.counts ??= new Map();
  x.item.counts.set(name, (x.item.counts.get(name) ?? 0) + 1);
  return x.item.counts;
}
function others(x) {
  x.item ??= new Item();
  x.item.list ??= [
    "c",
    "bb"
  ];
  let k = 0;
  k += Math.max(1, 2);
  x.item.id = k;
  x.item.id++;
  console.log("others", x.item.id, JSON.stringify([
    k
  ]), new Date(0).getTime());
  return x.item.list;
}
function callbacks(x) {
  x.item ??= new Item();
  x.item.list ??= [
    "c",
    "bb"
  ];
  if (!x.item.list.some((v)=>v === "k")) {
    x.item.list.push("k");
  }
  x.item.list.sort((a, b)=>a.length - b.length);
  for (const v of [
    "l"
  ]){
    x.item.list.push(v.toUpperCase());
  }
  return x.item.list;
}
function clear(x) {
  if (x.item !== null) {
    x.item.key = null;
  }
  return true;
}
function called(x) {
  x.item ??= new Item();
  x.item.key ??= "t";
  console.log("called", clear(x));
  return x.item.key;
}
function inCallback(x) {
  x.item ??= new Item();
  x.item.key ??= "t";
  [
    1
  ].forEach(()=>{
    [
      2
    ].forEach(()=>{
      clear(x);
    });
  });
  return x.item.key;
}
function byName(x) {
  x.item ??= new Item();
  x.item.key ??= "t";
  const wipe = ()=>{
    clear(x);
  };
  [
    1
  ].forEach(wipe);
  return x.item.key;
}
function aliased(x) {
  x.item ??= new Item();
  x.item.key ??= "t";
  const item = x.item;
  item.key = null;
  return x.item.key;
}
function gotten(x) {
  x.item ??= new Item();
  x.item.key ??= "t";
  const one = x.item.wiped;
  return one > 0 ? x.item.key : one;
}
function reflected(x) {
  x.item ??= new Item();
  x.item.key ??= "t";
  Reflect.set(x.item, "key", null);
  return x.item.key;
}
function literalGetter(x) {
  x.item ??= new Item();
  x.item.key ??= "t";
  const { v } = {
    get v () {
      clear(x);
      return 1;
    }
  };
  return v > 0 ? x.item.key : v;
}
const target = new EventTarget();
function dispatched(x) {
  x.item ??= new Item();
  x.item.key ??= "t";
  target.dispatchEvent(new Event("wipe"));
  return x.item.key;
}
function branched(x, wipe) {
  x.item ??= new Item();
  if (wipe) {
    x.item.key ??= "t";
    clear(x);
  } else {
    x.item.key ??= "u";
  }
  return x.item.key;
}
console.log(pushed(new Holder()).length, counted(new Holder(), "n").size);
console.log(others(new Holder()).length, callbacks(new Holder()).join());
console.log(called(new Holder()), inCallback(new Holder()), byName(new Holder()));
console.log(aliased(new Holder()), gotten(new Holder()));
console.log(reflected(new Holder()), literalGetter(new Holder()));
const kept = new Holder();
target.addEventListener("wipe", ()=>{
  clear(kept);
});
console.log(dispatched(kept));
console.log(branched(new Holder(), true), branched(new Holder(), false));
