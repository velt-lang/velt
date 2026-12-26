// `Object.getPrototypeOf` of an `unknown` in a program whose cast of an `any` may make a view of an
// object. A view is a proxy inside, whose prototype is its target's. This file must not name the
// global for one, not even in a comment: that loads more of std, and the fault doesn't show.
class Point {
  x = 1;
}

class Failure extends Error {}

const same = (a, b) => Object.getPrototypeOf(a) === Object.getPrototypeOf(b);
const never = (a) => Object.getPrototypeOf(a) === Object.prototype;
const failed = (a) => a instanceof Error && !(a instanceof TypeError);

function viaFunction(a) {
  return Object.getPrototypeOf(a) === Object.prototype;
}

class Held {
  plain = ((a) => Object.getPrototypeOf(a) === Object.prototype)({ n: 1 });
}

const isNull = (a) => Object.getPrototypeOf(a) === null;
try {
  null.x;
} catch (e) {
  console.log(e.name, failed(e), same(e, new TypeError("t")), same(e, {}));
}
const madeBy = (a) => a.constructor === Point;
console.log(madeBy({}));
console.log(isNull(Object.create(null)), isNull({}), isNull(new Point()));
const read = JSON.parse('{ "a": { "b": 1 }, "list": [1] }');
console.log(isNull(read));
console.log(viaFunction({}), new Held().plain, typeof never, failed(1));
const read2 = JSON.parse('{ "a": { "b": 1 } }');
const wide = read2;
console.log(same(wide, {}));
