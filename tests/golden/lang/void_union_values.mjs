// Node twin of void_union_values.velt.
function report(cb, e) {
  const r = cb(e);
  return r === undefined ? "nothing" : String(r);
}
function log(s) {
  console.log("log", s);
}
console.log(report((e) => e === "x", "x"));
console.log(report((e) => log(e), "y"));
console.log(report((e) => { log(e); }, "z"));
function direct(cb) {
  return String(cb("d"));
}
console.log(direct((e) => log(e)));
function maybe(flag) {
  if (flag) return 1;
  return log("maybe");
}
console.log(maybe(true), maybe(false));
const v = log("let");
console.log(v === undefined);
const plain = maybe(true);
const back = plain;
console.log(plain, back);
function each(xs, f) {
  return xs.map((x) => String(f(x))).join(",");
}
console.log(each([1, 2], (x) => log(String(x))));
const k = () => 2;
const again = k;
console.log(k(), again());
