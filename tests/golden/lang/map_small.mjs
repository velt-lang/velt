// Node twin of map_small.velt.
const m = new Map();
m.set("a", 1).set("b", null).set("c", 3);
m.delete("a");
console.log([...m.keys()].join(","), m.get("b"), m.has("b"), m.has("a"), m.size);
m.set("a", 4);
console.log([...m.entries()].map(([k, v]) => `${k}=${v}`).join(","));
for (let i = 0; i < 12; i++) m.set(`k${i}`, i % 3 == 0 ? null : i);
m.delete("k1");
m.delete("b");
console.log(m.size, [...m.keys()].join(","), m.get("k0"), m.has("k0"), m.get("k11"));
const seen = [];
const n = new Map([["x", 1], ["y", 2], ["z", 3], ["w", 4]]);
for (const [k, v] of n) {
  seen.push(k);
  if (k == "x") { n.delete("y"); n.set("v", 5); }
}
console.log(seen.join(","), [...n.keys()].join(","));
const r = { title: "t", n: 2, gone: true, z: null };
delete r.gone;
r.extra = 7;
const copy = { ...r, more: 1 };
delete copy.title;
console.log(Object.keys(r).join(","), JSON.stringify(r), JSON.stringify(copy), "title" in copy, copy.z);
const big = {};
for (let i = 0; i < 10; i++) big[`p${i}`] = i;
delete big.p3;
big.p3 = 33;
console.log(Object.keys(big).join(","), big.p3, big.p9);
const s = new Set(["a", "b", "c"]);
s.delete("b");
s.add("b");
console.log([...s].join(","), s.has("b"), s.size);
