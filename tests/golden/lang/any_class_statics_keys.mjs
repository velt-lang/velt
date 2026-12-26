// The static members of a class held as `any`, asked for without a read: its methods and accessors
// are its own keys, though `Object.keys` lists none, and `for…in` visits its base class's static
// fields too (#7414).
class Shape {
  static made = 3;

  static make() {
    return 7;
  }

  static get last() {
    return Shape.made;
  }

  static #hidden = 4;

  static count() {
    return Shape.#hidden;
  }
}

class Square extends Shape {
  static sides = 4;

  static unit() {
    return 1;
  }
}

class Tile extends Square {}

const shape = Shape;
const square = Square;
const tile = Tile;

for (const key of ["make", "made", "last", "count", "#hidden", "name", "none", ""]) {
  console.log(key, Object.hasOwn(shape, key), Object.hasOwn(square, key));
}
console.log(Object.hasOwn(square, "unit"), Object.hasOwn(square, "sides"));
console.log(Object.hasOwn(tile, "unit"), Object.hasOwn(tile, "sides"));

console.log(Reflect.ownKeys(shape).join());
console.log(Reflect.ownKeys(square).join());
console.log(Reflect.ownKeys(tile).join());

function visited(o) {
  let out = "";
  for (const key in o) {
    out += ` ${key}=${o[key]}`;
  }
  return out;
}

console.log("shape:" + visited(shape));
console.log("square:" + visited(square));
console.log("tile:" + visited(tile));

// One of the class's own, added later, comes before those of its base class.
square.extra = 5;
console.log("square:" + visited(square));

const plain = { a: 1, b: 2 };
console.log("plain:" + visited(plain));

const registry = { square: Square };
for (const key in registry.square) {
  if (Object.hasOwn(registry.square, key)) {
    console.log("own", key);
  }
}

const twice = (n)         => n * 2;
twice.note = "x";
console.log("function:" + visited(twice), Object.hasOwn(twice, "make"));

// What isn't a class with static members lists none, though the program has one.
class Point {
  x = 1;
}

const others = [Point, twice, visited, Date, Map, Math.max];
for (const other of others) {
  console.log(Object.hasOwn(other, "make"), Object.hasOwn(other, "name"), visited(other));
}
console.log(Reflect.ownKeys(twice).includes("make"), Object.keys(twice).join());

// A class's own static `name` and `length` have the place every function's have, and hide those of
// a base class.
class Named {
  static first = 1;
  static name = "n";
  static length = 7;
}

class Renamed extends Named {
  static own = 2;
}

const named = Named;
const renamed = Renamed;
console.log(Reflect.ownKeys(named).join(), "keys:" + visited(named));
console.log(Reflect.ownKeys(renamed).join(), "keys:" + visited(renamed));
