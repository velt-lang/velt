// The Node twin of tests/golden/lang/new_through_any.velt; its .out is what Node 22 prints.
const fv = 5;
const o = { ob: 1, n: null };
try {
  new fv();
} catch (e) {
  console.log(String(e));
}
try {
  new o.ob();
} catch (e) {
  console.log(String(e));
}
const log = [];
function arg(n) {
  log.push("arg" + n);
  return n;
}
function make(v) {
  return new v(arg(1), arg(2));
}
try {
  make("x");
} catch (e) {
  console.log(e instanceof TypeError, e.message, log.join(","));
}
try {
  new o.n();
} catch (e) {
  console.log(e.message);
}
console.log("end");
