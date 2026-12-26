// The static members of a class held as `any`, asked for without a read: its methods and accessors
// are its own keys, though `Object.keys` lists none, and `for…in` visits its base class's static
// fields too (#7414).
class Shape {
  static made = 3;

  static make(): number {
    return 7;
  }

  static get last(): number {
    return Shape.made;
  }

  static #hidden = 4;

  static count(): number {
    return Shape.#hidden;
  }
}

class Square extends Shape {
  static sides = 4;

  static unit(): number {
    return 1;
  }
}

class Tile extends Square {}

const shape: any = Shape;
const square: any = Square;
const tile: any = Tile;

for (const key of ["make", "made", "last", "count", "#hidden", "name", "none", ""]) {
  console.log(key, Object.hasOwn(shape, key), Object.hasOwn(square, key));
}
console.log(Object.hasOwn(square, "unit"), Object.hasOwn(square, "sides"));
console.log(Object.hasOwn(tile, "unit"), Object.hasOwn(tile, "sides"));

console.log(Reflect.ownKeys(shape).join());
console.log(Reflect.ownKeys(square).join());
console.log(Reflect.ownKeys(tile).join());

function visited(o: any): string {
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

const plain: any = { a: 1, b: 2 };
console.log("plain:" + visited(plain));

const registry: Record<string, any> = { square: Square };
for (const key in registry.square) {
  if (Object.hasOwn(registry.square, key)) {
    console.log("own", key);
  }
}

const twice: any = (n: number): number => n * 2;
twice.note = "x";
console.log("function:" + visited(twice), Object.hasOwn(twice, "make"));
