// `Object.getPrototypeOf` of an `any` holding each kind of value, asked at several places: they all
// call one function (velt_sema `object_prototypes.rs`), so each must know what the others do.

class Point { x = 1; }
class Point3 extends Point { z = 3; }
class Other { x = 1; }

function proto(v) { return Object.getPrototypeOf(v); }
function ofUnknown(v) { return Object.getPrototypeOf(v); }
function ofObject(v) { return Object.getPrototypeOf(v); }

const bare = Object.create(null);
const proxied = new Proxy(new Point3(), {});
const proxiedList = new Proxy([1, 2], {});

function name(p) {
  if (p === null) return "null";
  if (p === Point.prototype) return "Point";
  if (p === Point3.prototype) return "Point3";
  if (p === Other.prototype) return "Other";
  if (p === Array.prototype) return "Array";
  if (p === Map.prototype) return "Map";
  if (p === Set.prototype) return "Set";
  if (p === Promise.prototype) return "Promise";
  if (p === Object.prototype) return "Object";
  return "another";
}

const values = [
  new Point(), new Point3(), new Other(), bare, proxied, proxiedList, { a: 1 }, [1], ["a"],
  new Map (), new Set (), Promise.resolve(1), (x) => x, 1, "text", true,
];
for (const v of values) {
  const inPlace = Object.getPrototypeOf(v);
  console.log(name(proto(v)), name(ofUnknown(v)), name(inPlace), inPlace === proto(v));
}
console.log(name(ofObject(new Point3())), name(ofObject([1])), name(ofObject({ b: 2 })));

// A walk up the chain, and the prototype of a prototype.
let steps = "";
for (let p = proto(new Point3()); p !== null; p = Object.getPrototypeOf(p)) steps += name(p) + " ";
console.log(steps);

// The value is asked once.
let asked = 0;
function next() { asked++; return new Point(); }
console.log(name(Object.getPrototypeOf(next())), asked);
