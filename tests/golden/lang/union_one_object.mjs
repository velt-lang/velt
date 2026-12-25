// One object held under two members of a union (a class and its subclass, a class and an interface
// it implements) is one value (#5379): `===`, `switch`, `Object.is`, searches, `Set` and `Map` keys.

class Animal {
  name;
  constructor(name) {
    this.name = name;
  }
}

class Dog extends Animal {
  call() {
    return this.name;
  }
}

class Puppy extends Dog {}

const d = new Dog("rex");
const e = new Dog("rex");
const base = [d];
const u = base;
console.log("1", u.indexOf(d), u.includes(d), u.includes(e));
const both = [d];
both.push(d);
console.log(
  "2",
  both.indexOf(d),
  both.lastIndexOf(d),
  both[0] === both[1],
  both[0] == both[1],
  both[0] !== both[1],
);
const pets = [d];
const asPet = d;
pets.push(asPet);
console.log("3", pets.indexOf(d), pets.lastIndexOf(d), pets.indexOf(asPet), pets[0] === pets[1]);
const s = new Set ();
s.add(d);
s.add(d);
console.log("4", s.size, s.has(d), s.has(d), s.has(e));
const m = new Map ();
m.set(d, 1);
m.set(asPet, 2);
console.log("5", m.size, m.get(d), m.get(asPet));
const n = [d, null];
console.log("6", n.indexOf(d), n[0] === d, n[1] === null);
const x = d;
const y = d;
console.log("7", x === y, Object.is(x, y));

function same (a, b) {
  return a === b;
}

console.log("8", same (d, d));
const three = [new Puppy("p")];
three.push(three[0]);
three.push(three[0]);
console.log("9", three[0] === three[1], three[1] === three[2], three.indexOf(three[2]));
switch (both[0]) {
  case both[1]:
    console.log("10 same");
    break;
  default:
    console.log("10 other");
}
const a1 = both[0];
const a2 = both[1];
console.log("12", a1 === a2);
