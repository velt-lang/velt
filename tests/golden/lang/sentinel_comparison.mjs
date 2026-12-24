// Node twin of sentinel_comparison.velt.
class Item {
  constructor(n) {
    this.n = n;
  }
  n;
}
function mount(v) {
  if (v == null || v === false || v === true) {
    return "nothing";
  }
  return v.type;
}
function known(i) {
  return i !== null && i !== 0 ? "item " + i.n : "none";
}
function either(s) {
  if ("off" === s) return "off";
  return s == void 0 ? "undefined" : `on ${s}`;
}
function generic(x, none) {
  return x === none || x === 0;
}
let calls = 0;
function next() {
  calls++;
  return new Item(calls);
}
console.log(mount({ type: "p", key: null }), known(new Item(3)));
console.log(either("off"), either("x"), either(4));
console.log(generic(0, 1), generic(2, 1), generic("a", "a"), generic(new Item(1), new Item(1)));
console.log(next() === false, next() != 1, calls);
const held = false;
console.log(held === false, held !== true);
