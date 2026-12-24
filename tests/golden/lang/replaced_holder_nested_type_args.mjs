// Node twin of replaced_holder_nested_type_args.velt.
class Hooked {
  constructor(n) {
    this.n = n;
  }
  n;
  [Symbol.dispose]() {
  }
}
function isPrim(v) {
  return typeof v === "string" || typeof v === "number" || typeof v === "boolean";
}
function box(v) {
  if (isPrim(v)) {
    return box({ value: v });
  }
  const kept = { v, h: new Hooked(1) };
  return kept.v;
}
const o = { inner: { v: 1 } };
function g() {
  return box("abc").value.length;
}
o.inner.v = g();
console.log(o.inner.v);
