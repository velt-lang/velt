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
  const g = {};
  Object.defineProperty(g, "twice", { get: () => st.v * 2, configurable: true });
  Object.defineProperty(g, "hidden", { value: "h", enumerable: false, writable: true, configurable: true });
  Object.defineProperty(g, "fn", { get: () => (x) => x + st.v, configurable: true });
  const b = g;
  console.log(b.twice, b.hidden, b.fn(1), JSON.stringify(b), Object.keys(b).length);
  b.hidden = "changed";
  console.log(g["hidden"], b.hidden);
  const plain = { x: 1 };
  const p = plain;
  p.y = 2;
  console.log(p.x, p.y, p.none, "x" in p, Object.keys(p).join());
}
main();
