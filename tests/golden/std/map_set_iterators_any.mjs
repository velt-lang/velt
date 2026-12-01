// A `Map`'s or a `Set`'s iterator held in an `any` is iterated by `for...of` and spread there,
// as Node iterates it (#3842): through `any` both take the values the iterator has left.

class Sq {
  constructor(s) {
    this.side = s;
  }
  area() {
    return this.side * this.side;
  }
}

function viaAny(x) {
  const out = [];
  for (const v of x) {
    out.push(`${v}`);
  }
  return out.join(",");
}

function spreadAny(x) {
  return JSON.stringify([...x]);
}

const m = new Map([
  ["a", 1],
  ["b", 2],
]);
const s = new Set([7, 8]);
console.log(viaAny(m.keys()), viaAny(m.values()), viaAny(s.values()));
console.log(spreadAny(m.values()), spreadAny(m.entries()), spreadAny(s.entries()));
const it = m.keys();
it.next();
for (const x of it) {
  console.log("held", x);
}
console.log(spreadAny(it), viaAny([3, 4]));

// Values of every type: an interface (read through its method), a union, `any`, an object, an
// array and a function, and a `Set` of an interface; a loop left early leaves the rest.
const unions = new Map([[0, 1], [1, "x"]]).values();
for (const x of unions) {
  console.log("union", typeof x, x);
}
const shapes = new Map([["a", new Sq(2)], ["b", new Sq(3)]]).values();
for (const v of shapes) {
  console.log("interface", v.area());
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
  console.log("array", v.length);
}
const fns = new Map([[0, () => 7]]).values();
for (const f of fns) {
  console.log("function", typeof f);
}
const shapeSet = new Set([new Sq(4)]).values();
for (const v of shapeSet) {
  console.log("set interface", v.area());
}
const shapeMap = new Map([["a", new Sq(1)], ["b", new Sq(5)], ["c", new Sq(6)]]);
const left = shapeMap.values();
for (const v of left) {
  console.log("left first", v.area());
  break;
}
for (const v of left) {
  console.log("left rest", v.area());
}
