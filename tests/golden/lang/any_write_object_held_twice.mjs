// An object that is held twice in what a write through `any` passes, and is no object of the declared type:
// it is looked at in each place, and what each look made is gone after it.
class H {
  tree = null;
  item = null;
  pair = null;
  trees = [];
  byName = new Map();
}
const h = new H();
const w = h;
function tryIt(what, f) {
  try { f(); console.log(what, "ok"); } catch (e) { console.log(what, e.message); }
}
function sum(t) { return t === null ? 0 : t.v + sum(t.l) + sum(t.r); }
function twice(v, deep) {
  let same = { v, l: null, r: null };
  for (let i = 0; i < deep; i++) same = { v: 1, l: same, r: same };
  return same;
}
for (const v of [1, 2.5]) {
  for (const deep of [0, 1, 2, 3, 6]) {
    const t = twice(v, deep);
    tryIt(`tree ${v} ${deep}`, () => { w.tree = t; });
    console.log(sum(h.tree));
  }
}
// One that holds itself is looked at once.
const leaf = { v: 3, l: null, r: null };
const ring = { v: 1, l: leaf, r: leaf };
leaf.l = ring;
tryIt("ring", () => { w.tree = ring; });
console.log(h.tree.l.v, h.tree.r.v, h.tree.l.l.v);
leaf.l = null;
h.tree = null;
const item = { n: 4, s: "a" };
const items = [item, item, item];
console.log(items[2].n);
tryIt("tuple", () => { w.pair = items; });
console.log(h.pair[0].n, h.pair[1].s, h.pair[2].n);
const kept = [];
for (let i = 0; i < 20; i++) kept.push({ v: i, l: null, r: null });
tryIt("array", () => { const t = twice(5, 1); w.trees = [t, t, t]; });
console.log(h.trees.map(sum).join());
tryIt("map", () => { const t = twice(6, 2); w.byName.set("a", t); w.byName.set("b", t); });
console.log(sum(h.byName.get("a")), sum(h.byName.get("b")));
console.log(kept.map((k) => k.v).join());
