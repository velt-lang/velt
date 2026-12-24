// The Node twin of recursive_union_fields.velt.
const leaf = { t: "a", k: 1 };
const un = { t: "b", u: leaf };
console.log(un.t, un);
if (un.t === "b" && un.u !== null && un.u.t === "a") {
  un.u.k += 4;
  console.log(un.u.k, un.u === leaf, leaf.t === "a" ? leaf.k : -1);
}
console.log(JSON.stringify({ t: "b", u: null }));

function depth(u) {
  return u === null ? 0 : u.t === "a" ? 1 : 1 + depth(u.u);
}
let deep = { t: "a", k: 0 };
for (let i = 0; i < 1000; i++) deep = { t: "b", u: deep };
console.log(depth(deep));

const undef = { t: "b", u: { t: "a", k: 2 } };
if (undef.t === "b" && undef.u !== undefined && undef.u.t === "a") console.log(undef.u.k);

const opts = [{ t: "b" }, { t: "b", u: { t: "a", k: 3 } }];
for (const o of opts) console.log(o.t === "b" && o.u && o.u.t === "a" ? o.u.k : "none", o);

for (const n of [{ t: "b", u: 7 }, { t: "b", u: "s" }, { t: "b", u: { t: "a", k: 4 } }]) {
  if (n.t === "b") console.log(typeof n.u, typeof n.u === "object" && n.u.t === "a" ? n.u.k : n.u);
}

// Held by value, always one more level down.
const next = { next: { next: 3 } };
console.log(next);
const value = (n) => (n.op === "lit" ? n.v : !value(n.of));
console.log(value({ op: "not", of: { op: "not", of: { op: "lit", v: true } } }));

const end = { t: "end" };
function count(h) {
  if (h === null) return 0;
  switch (h.t) {
    case "list": return 1 + h.of.reduce((n, x) => n + count(x), 0);
    case "map": { let n = 1; for (const x of h.of.values()) n += count(x); return n; }
    case "record": { let n = 1; for (const x of Object.values(h.of)) n += count(x); return n; }
    case "pair": { const [x, n] = h.of; return n + count(x); }
    case "fn": return 1 + count(h.of());
    case "in": return h.n + count(h.of.deeper);
    case "end": return 1;
  }
}
const m = new Map();
m.set("x", end);
m.set("y", null);
const all = {
  t: "list",
  of: [null, end, { t: "map", of: m }, { t: "record", of: { p: end, q: null } }, { t: "pair", of: [end, 10] }, { t: "fn", of: () => end }, { t: "in", of: { deeper: end }, n: 100 }],
};
console.log(count(all));

// Members with names of their own, and unions that name each other.
function ev(e) {
  if (e.k === "lit") return e.v;
  if (e.k === "neg") return -ev(e.e);
  return e.op === "+" ? ev(e.l) + ev(e.r) : ev(e.l) * ev(e.r);
}
const sum = { k: "bin", op: "+", l: { k: "lit", v: 1 }, r: { k: "neg", e: { k: "lit", v: 3 } } };
console.log(ev({ k: "bin", op: "*", l: sum, r: { k: "lit", v: 5 } }));

const ab = { t: "a", b: { t: "b", a: { t: "a", b: { t: "stop", s: "done" } } } };
const walk = (x) => {
  if (x === null) return "null";
  if (x.t === "a") return "a>" + walk(x.b);
  if (x.t === "b") return "b>" + walk(x.a);
  return x.t === "end" ? `end ${x.n}` : x.s;
};
console.log(walk(ab));

function size (t) {
  if (t === null) return 0;
  if ("leaf" in t) return 1;
  return size(t.l) + size(t.r);
}
const nums = { v: 1, l: { leaf: true }, r: { v: 2, l: null, r: { leaf: true } } };
const strs = { v: "x", l: { v: "y", l: null, r: null }, r: null };
console.log(size(nums), size(strs), strs);

// Not in an object type: the name beside a nothing.
const flat = (n) => (n === null ? "-" : typeof n === "string" ? n : n.map(flat).join(""));
console.log(flat(["a", null, ["b", [null, "c"]]]));

// In a tuple with an array rest, held by an object type.
const row = { items: ["a", null, { n: 1 }, { items: ["b"] }] };
console.log("items" in row ? row.items.length : row.n, row);
const kids = { kids: ["a", "b", { kids: ["c"] }] };
console.log(typeof kids === "string" ? kids : kids.kids.length, kids);

// Generic code reads the fields of a union its object types only refer to.
function leaves(m) {
  if (m === null) return 0;
  if ("v" in m) return 1;
  let n = leaves(m.make());
  for (const k of m.kids) n += leaves(k);
  for (const k of m.by.values()) n += leaves(k);
  return n;
}
const one = { v: "x" };
const by = new Map();
by.set("k", one);
console.log(leaves({ kids: [one, { kids: [one], by, make: () => null }], by, make: () => one }));
