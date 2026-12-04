// The Node twin of object_copy_optional_into_unknown.velt.
function show(l) {
  return JSON.stringify(l) + " " + ("inner" in l) + " " + typeof l.inner;
}

const d = { inner: { deep: "x" } };
console.log(show(d));
d.inner.deep = "changed";
const l = d;
console.log(JSON.stringify(l.inner), l.inner === d.inner);
const e = {};
console.log(show(e));
const f = { inner: undefined, n: undefined };
console.log(show(f), Object.keys(f).join(","));

const r = { inner: {} };
const lr = r;
r.inner.deep = "late";
console.log(JSON.stringify(lr));

const rows = [d, e];
console.log(rows.length, JSON.stringify(rows));

const m = { a: { b: { c: "deepest" } } };
const lm = m;
console.log(JSON.stringify(lm));

const p = { s: "s", xs: ["z"] };
const lp = p;
console.log(JSON.stringify(lp));
