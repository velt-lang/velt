// Node twin of tests/golden/lang/any_iterator_next_values.velt.
class Sq {
  constructor(s) { this.s = s; }
  area() { return this.s * this.s; }
}
function* gen() { yield "g"; yield undefined; }
function show(label, it) {
  const a = it.next();
  const b = it.next();
  const c = it.next();
  console.log(label, typeof a.value, a.done, typeof b.value, b.done, c.value, c.done);
}
show("num", new Map([["a", 1], ["b", 2]]).values());
show("str", new Set(["x", "y"]).values());
show("mixed", new Map([[0, 1], [1, "x"]]).values());
show("arr", new Map([[0, [1, 2]]]).values());
show("obj", new Map([[0, { a: 1 }]]).values());
show("any", new Map([[0, undefined], [1, null]]).values());
show("entries", new Map([["k", 3]]).entries());
show("gen", gen());
const shapes = new Map([["a", new Sq(2)]]).values();
const r = shapes.next();
console.log("shape", r.value.area(), r.done, shapes.next().done);
const nums = [5, 6][Symbol.iterator]();
const n = nums.next();
console.log("array", n.value + 1, n.done);
const kept = new Map([["z", 9]]).values();
const k = kept.next();
k.value = "changed";
console.log("write", k.value, k.done);
