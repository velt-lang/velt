class Box {
  constructor(v) {
    this.v = v;
  }
}
class Sub extends Box {}
class Deeper extends Sub {
  w = 2;
}
const a = new Sub(1);
console.log(a.v);
const d = new Deeper(3);
const db = d;
console.log(db.v, db instanceof Deeper);
const plain = new Box(4);
console.log(plain.v);
const items = [new Sub(5), new Box(6), new Deeper(7)];
let sum = 0;
for (const x of items) {
  sum += x.v;
}
console.log(sum);
