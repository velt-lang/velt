class Key {
  id;
  constructor(id) {
    this.id = id;
  }
}
const item = (n) => ({
  n,
});
const text = (s) => "a key long enough for the heap " + s;
const m = new Map();
m.set("a", null);
m.set("b", item(2));
m.set("a", null);
console.log(m.size, m.has("a"), m.get("a") == null, m.get("b"));
for (const [k, v] of m) console.log(k, v, v === null);
m.forEach((v, k) => console.log(k, v));
console.log([...m.keys()], [...m.values()], [...m.entries()]);
console.log(m, new Map(m), structuredClone(m).size);
const values = m.values();
console.log(values.next(), values.next(), values.next());
m.set("a", item(1));
console.log(m);
m.set("a", null);
console.log(m.delete("a"), m.delete("a"), m);
const many = new Map();
for (let i = 0; i < 40; i++) many.set(text(i), i % 3 === 0 ? null : item(i));
for (let i = 0; i < 40; i += 4) many.delete(text(i));
const nulls = () => [...many.values()].filter((v) => v === null).length;
console.log(many.size, [...many.keys()].length, nulls());
for (let i = 40; i < 90; i++) many.set(text(i), item(i));
console.log(many.size, nulls(), many.has(text(3)), many.has(text(0)));
for (const k of [...many.keys()]) many.delete(k);
console.log(many.size, many);
const walked = new Map();
for (let i = 0; i < 8; i++) walked.set(i, i % 2 ? null : item(i));
for (const [k, v] of walked) {
  if (k === 3) {
    walked.delete(5);
    walked.delete(4);
    walked.set(20, null);
  }
  console.log(k, v);
}
const s = new Set([null, item(1), null]);
console.log(s.size, s.has(null), s);
for (const x of s) console.log(x);
console.log(s.isSupersetOf(new Set([null])), s.delete(null), s);
const keyed = new Map([[null, text("one")]]);
keyed.set(new Key(1), "b");
keyed.set(null, text("two"));
console.log(keyed.size, keyed.get(null), keyed);
const r = {
  a: null,
  b: item(1),
};
delete r["b"];
r["c"] = item(2);
console.log(r, Object.keys(r), Object.values(r), Object.entries(r), "a" in r);
for (const k in r) console.log(k, r[k] == null);
console.log(
  {
    ...r,
    d: item(4),
  },
  JSON.stringify(r),
);
const held = m.set("z", null);
console.log(held.size, held);
const record = r;
console.log(record, record.a == null, Object.keys(record));
