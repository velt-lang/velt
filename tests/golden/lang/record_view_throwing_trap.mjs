// Node twin of record_view_throwing_trap.velt.
const bad = new Proxy({}, {
  get(_t, k) {
    if (k === "bad") {
      throw new Error("x " + k);
    }
    return 1;
  },
});
const o = { a: 1 };
const r = o;
console.log(r.a, "a" in r, Object.keys(r));
try {
  console.log(bad.bad);
} catch (e) {
  console.log((e).message);
}
