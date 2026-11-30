// The Node twin of bound_primitive_expected.velt.
function assign(x) {
  const n = x;
  return n;
}
function back(x) {
  return x;
}
function compound(x) {
  let s = 1;
  s -= x;
  s *= x;
  return s;
}
function args(x) {
  return Math.max(x, 2) + Math.abs(x);
}
function either(x, c) {
  const w = c ? x : 1;
  return w;
}
function typed(x, c) {
  const z = c ? x : -x;
  return z;
}
function sum(x) {
  let s = 0;
  s += x;
  s = s + (x > 2 ? x : 0);
  return s;
}
function maybe(x) {
  return x;
}
function text(s, c) {
  const w = c ? s : "none";
  let out = "";
  out += s;
  return w + out;
}
console.log(assign(1), back(2), compound(3), args(-5));
console.log(either(3, true), either(3, false), typed(4, false), sum(5), maybe(6));
console.log(text("q", true), text("q", false));
