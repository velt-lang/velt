// Node twin of map_set_iterators_any_kinds.velt.
// A `Map`'s or a `Set`'s iterator held in an `any`, of values of every type (an interface, a
// union, `any`, an object, an array, a function), iterated by `for...of` in a program that uses no
// member of an `any` itself: the loop reads the iterator through its own keys (#3842).
class Sq {
  constructor(s) {
    this.side = s;
  }
  area() {
    return this.side * this.side;
  }
}
function main() {
  const u = new Map([[0, 1], [1, "x"]]).values();
  for (const x of u) {
    console.log("union", typeof x, x);
  }
  const shapes = new Map([["a", new Sq(2)], ["b", new Sq(3)]]).values();
  for (const v of shapes) {
    console.log("interface", typeof v);
  }
  const anys = new Map([[0, 1], [1, "y"], [2, true]]).values();
  for (const v of anys) {
    console.log("any", typeof v, v);
  }
  const objs = new Map([[0, { a: 1 }]]).values();
  for (const v of objs) {
    console.log("object", typeof v);
  }
  const arrs = new Map([[0, [1, 2]], [1, [3]]]).values();
  for (const v of arrs) {
    console.log("array", typeof v);
  }
  const fns = new Map([[0, () => 7]]).values();
  for (const f of fns) {
    console.log("function", typeof f);
  }
  const set = new Set([new Sq(4)]).values();
  for (const v of set) {
    console.log("set interface", typeof v);
  }
}
main();
