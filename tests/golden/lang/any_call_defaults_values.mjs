// The Node twin of tests/golden/lang/any_call_defaults_values.velt; its .out is what Node 22 prints.
function plain(x = 5, s = "s") {
  return x * 2 + s;
}
const f = plain;
console.log(f(), f(undefined, "t"), f(3), f === plain);
const p = plain;
const q = p;
console.log(q(), q === f, plain(), plain(1));

function gen(x, n = 2) {
  return `${x}:${n}`;
}
const h = gen;
const a = gen;
console.log(h("a"), h("b", 5), a("c"), a("d", undefined), a("e", 1));

function early(a, b = a + 1) {
  return a * 10 + b;
}
const e = early;
console.log(e(1), e(1, undefined), e(1, 3));

let calls = 0;
function side() {
  calls++;
  return 7;
}
function eff(x = side()) {
  return x;
}
const ef = eff;
console.log(ef(), ef(2), ef(undefined), calls);
const fs = [eff, early];
console.log(fs[0](), fs[1](4), calls);

function rec(n = 3) {
  const self = rec;
  return n <= 0 ? 0 : n + self(n - 1);
}
console.log(rec());

const arrow = (x = 8, y = x - 6) => `${x} ${y}`;
const ar = arrow;
console.log(ar(), ar(undefined, 3), arrow(), arrow(1));
function holder() {
  const k = 4;
  return (m = k * 2) => m + k;
}
const cl = holder();
console.log(cl(), cl(1));
function none() {
  const k = 3;
  return (m = k * 2) => m + k;
}
console.log(none()());

function boomer() {
  throw new Error("boom");
}
function thrower(x = boomer()) {
  return x;
}
function rest(a = 1, ...xs) {
  return `${a}:${xs.length}`;
}
const th = thrower;
try {
  console.log(th(3));
  th();
} catch (e) {
  console.log("caught", e.message);
}
const ra = rest;
const rt = rest;
console.log(ra(), ra(5), ra(undefined, 2, 3), rt(), rt(6, 7));
function viaAny() {
  const ta = thrower;
  try {
    ta();
  } catch (e) {
    console.log("caught any", e.message);
  }
  console.log(ta(5));
}
viaAny();

const counter = {
  n: 2,
  add(by = 3) {
    return this.n + by;
  },
};
const oc = counter;
console.log(counter.add(), oc.add(), oc.add(undefined), oc.add(1));
function localDefault() {
  class L {
    v = 1;
  }
  const f = (K = L) => K === L;
  const fa = f;
  return f() && fa();
}
console.log(localDefault());
