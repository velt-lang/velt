// The Node twin of tests/golden/lang/generic_result_only.velt; its .out is what Node 22 prints.
function u() {
  return [];
}
function h() {
  return [];
}
function d() {
  return [];
}
console.log(u().length, h().length, d().length);
const xs = u();
xs.push(1);
console.log(xs.length);
function make() {
  return new Map();
}
const m = make();
console.log(m.size);
