// Node twin of call_signature_set_nullable.velt.
function impl(x) {
  return typeof x === "number" ? x * 2 : x + "!";
}
function pick(on) {
  return on ? impl : null;
}
function run(f) {
  if (f === undefined) {
    return "none";
  }
  return f("a") + f(2);
}
const s = pick(true);
const n = pick(false);
console.log(s === null, s !== null, n === null, n == null);
if (s !== null) {
  console.log(typeof s, s(3), s("b"));
}
console.log(run(), run(impl));
// An object holding a set is itself: comparing it is comparing the object.
const h1 = { f: impl };
const h2 = { f: h1.f };
console.log(h1 === h1, h1 === h2, h1 !== h2, h2.f(1));
// A set never equals a primitive, as a function never does.
function isX(u) {
  return u === "x";
}
console.log(isX("x"), isX("y"), isX(impl));
