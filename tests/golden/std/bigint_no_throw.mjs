// The Node twin of tests/golden/std/bigint_no_throw.velt (the same program without its types).
function tag(v) {
  return typeof v;
}
function opt(v) {
  return typeof v;
}
function arr(v) {
  return typeof v[0];
}
class G {
  v;
  constructor(v) {
    this.v = v;
  }
  t() {
    return typeof this.v;
  }
}
console.log(tag(BigInt(2)), tag(BigInt(2)), opt(BigInt(2)), opt(null), arr([BigInt(2)]), new G(BigInt(2)).t());
const xs = [BigInt(3), BigInt(1), BigInt(2)];
xs.sort((a, b) => Number(a - b));
console.log(xs);
const ys = [BigInt(3), BigInt(1), BigInt(2)];
ys.sort((p, q) => (p < 1.5 ? -1 : q > 2 ? 1 : 0));
console.log(ys, ys.filter((y) => y >= 2));
const v = BigInt(5);
new Promise((res) => {
  res(v * v);
}).then((r) => console.log(r));
class Frac {
  n;
  d;
  constructor(n, d) {
    this.n = n;
    this.d = d;
  }
  toString() {
    return `${this.n + this.d} ${this.d.toString(16)}`;
  }
  toJSON() {
    return (this.n * this.n).toString();
  }
}
console.log(`${new Frac(BigInt(1), BigInt(2))}`, JSON.stringify(new Frac(BigInt(3), BigInt(1))));
let i = BigInt(0);
const counter = {
  [Symbol.iterator]: () => ({
    next: () => {
      i = i + BigInt(1);
      return i > BigInt(3) ? { done: true, value: undefined } : { done: false, value: i };
    },
  }),
};
for (const k of counter) {
  console.log("next", k);
}
function isPrimitive(value) {
  return value === null || (typeof value !== "object" && typeof value !== "function");
}
function inner(x) {
  return `primitive ${typeof x}`;
}
function kind(x) {
  if (isPrimitive(x)) {
    return inner(x);
  }
  return "object";
}
console.log(kind(BigInt(7)), kind([BigInt(1)]), kind(2));
