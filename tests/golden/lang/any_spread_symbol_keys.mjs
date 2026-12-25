// Node twin of any_spread_symbol_keys.velt.
const VNODE = /* @__PURE__ */ Symbol("vnode");
const NOTE = /* @__PURE__ */ Symbol("note");
const OTHER = /* @__PURE__ */ Symbol("note");
const GLOBAL = /* @__PURE__ */ Symbol.for("global");
class Tagged {
  kind = "tagged";
  [NOTE] = "n";
  [OTHER] = 2;
}
function create(type) {
  return { type, children: [], [VNODE]: true };
}
function isVNode(v) {
  return v[VNODE] === true;
}
let reads = 0;
function once(v) {
  reads++;
  return v;
}
const vnode = create("b");
const copy = { ...once(vnode) };
const changed = { ...once(vnode), type: "i", extra: 1 };
const twice = { ...copy, ...changed };
console.log(isVNode(copy), isVNode(changed), isVNode(twice), changed.type, reads);
console.log(Object.keys(copy).join(), JSON.stringify(changed));
const plain = { ...{ type: "p", children: [] } };
console.log(isVNode(plain), VNODE in plain);
const tagged = { ...new Tagged() };
console.log(tagged[NOTE], tagged[OTHER], tagged.kind, VNODE in tagged);
const marked = { ...{ id: 1, [GLOBAL]: "g" } };
console.log(marked[GLOBAL], marked[/* @__PURE__ */ Symbol.for("global")], marked.id);
const held = /* @__PURE__ */ Symbol("held");
const record = { a: 1 };
record[held] = "h";
record[VNODE] = true;
const spread = { ...record };
console.log(spread[held], isVNode(spread), spread.a);
record[held] = "later";
console.log(spread[held]);
const seen = [];
const proxy = new Proxy(record, {
  get(t, k) {
    seen.push(String(k));
    return Reflect.get(t, k);
  }
});
const through = { ...proxy };
console.log(through[held], isVNode(through), through.a, seen.join());
for (const v of [null, void 0, 5, "ab", [1, 2]]) {
  const s = { ...v };
  console.log(Object.keys(s).join(), VNODE in s);
}
class Reads {
  a = 1;
  [NOTE] = "own";
  get [VNODE]() {
    return true;
  }
}
class Calls extends Reads {
  [OTHER]() {
    return "called";
  }
}
for (const o of [new Reads(), new Calls()]) {
  const c = { ...o };
  console.log(c[NOTE], c[VNODE], VNODE in c, OTHER in c, Object.keys(c).join());
}
