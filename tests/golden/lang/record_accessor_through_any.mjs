// Node twin of record_accessor_through_any.velt.
function target(obj, key, write) {
  const t = { id: 1 };
  Object.defineProperty(t, key, {
    get: () => obj[key],
    set: (v) => {
      write(v);
    },
    configurable: true
  });
  return t;
}
function processor(binding) {
  const [o, k] = binding;
  console.log("read", o[k], k in o);
  return (v) => {
    o[k] = v;
  };
}
function through(u) {
  const a = u;
  return a.k;
}
function main() {
  const state = { name: "a", n: 1 };
  const log = [];
  for (const key of ["name", "n"]) {
    const t = target(state, key, (v) => {
      log.push(key + "=" + v);
      state[key] = v;
    });
    const write = processor([t, key]);
    write(key === "n" ? 7 : "b");
    console.log(state[key], t[key], t[key], Object.keys(t).join());
  }
  console.log(log.join());
  const st = { v: 1 };
  const r = {};
  Object.defineProperty(r, "k", {
    get: () => st.v,
    set: (v) => {
      st.v = v;
    },
    configurable: true
  });
  const a = r;
  console.log(a.k, a["k"], through(r), "k" in a, "z" in a, a.z);
  a.k = 6;
  a["k"] += 1;
  a.other = "o";
  console.log(st.v, r["k"], a.k, r["other"], a.other, Object.keys(a).join());
  const g2 = {};
  Object.defineProperty(g2, "twice", { get: () => st.v * 2, configurable: true });
  Object.defineProperty(g2, "hidden", {
    value: "h",
    enumerable: false,
    writable: true,
    configurable: true
  });
  Object.defineProperty(g2, "fn", { get: () => (x2) => x2 + st.v, configurable: true });
  const b = g2;
  console.log(b.twice, b.hidden, b.fn(1), JSON.stringify(b), Object.keys(b).length);
  b.hidden = "changed";
  console.log(g2["hidden"], b.hidden);
  const plain = { x: 1 };
  const p = plain;
  p.y = 2;
  console.log(p.x, p.y, p.none, "x" in p, Object.keys(p).join());
}
main();
const gone = { p: 1 };
const under = { v: 1 };
Object.defineProperty(gone, "k", {
  get: () => under.v,
  set: (v) => {
    under.v = v;
  },
  configurable: true
});
const g = gone;
delete g.k;
console.log("k" in g, g.k, Object.keys(g).join());
g.k = 5;
console.log(g.k, under.v, Object.keys(g).join());
delete g.p;
delete g.missing;
console.log(Object.keys(g).join());
const fixed = {};
Object.defineProperty(fixed, "f", { get: () => 7, configurable: false });
const x = fixed;
try {
  delete x.f;
  console.log("deleted");
} catch (e) {
  console.log(e.message);
}
console.log(x.f);
const grown = {};
for (let i = 0; i < 3; i++) {
  grown["k" + i] = i;
}
Object.defineProperty(grown, "h", { get: () => 2, configurable: true });
const grownAny = grown;
delete grown.k1;
for (let i = 5; i < 40; i++) {
  grown["k" + i] = i;
}
console.log("h" in grownAny, "k1" in grownAny, "k39" in grownAny, "toString" in grownAny, "z" in grownAny);
delete grownAny.h;
console.log("h" in grownAny, "toString" in grownAny, Object.keys(grown).length);
const bare = /* @__PURE__ */ Object.create(null);
Object.defineProperty(bare, "h", { get: () => 1, configurable: true });
const bareAny = bare;
bare.a = 1;
console.log("h" in bareAny, "a" in bareAny, "toString" in bareAny, "z" in bareAny);
