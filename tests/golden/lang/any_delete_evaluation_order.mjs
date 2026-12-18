// Node twin of tests/golden/lang/any_delete_evaluation_order.velt.
const rec = { a: 1, b: 2 };
const o = rec;
function obj() {
  console.log("object");
  return o;
}
function key() {
  console.log("key");
  return "a";
}
console.log(delete obj()[key()]);
console.log(Object.keys(o));
const arr = [1];
function arrv() {
  console.log("array");
  return arr;
}
function len() {
  console.log("len");
  return "length";
}
try {
  delete arrv()[len()];
} catch (e) {
  console.log(e.message);
}
