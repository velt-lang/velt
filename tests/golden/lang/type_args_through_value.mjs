class Box {
  value;
  constructor(value) {
    this.value = value;
  }
}
const make = (value) => new Box(value);
const size = (b) => b.value.length;
class Maker {
  field = make;
  static shared = make;
  static get lent() {
    return make;
  }
  get box() {
    console.log("read");
    return make;
  }
  method(value) {
    return new Box(value);
  }
  static made(value) {
    return new Box(value);
  }
}
class Shelf {
  first;
  constructor(first) {
    this.first = first;
  }
  /** Generic itself, in a class with a parameter of its own. */
  get pair() {
    return (value) => [this.first, new Box(value)];
  }
}
class Below extends Maker {
  own() {
    return size(super.box([1])) + size(super.method([1, 2]));
  }
  static own() {
    return size(super.lent([])) + size(super.made([1]));
  }
}
class LongShelf extends Shelf {
}
const pick = (m, one) => one ? m : null;
function main() {
  const m = new Maker();
  const b = new Below();
  const maybe = m;
  const none = pick(m, false);
  const o = { box: make };
  const lit = { box: make };
  console.log(size(m.box([])));
  console.log(size(m.method([])));
  console.log(size(m.field([])));
  console.log(size(b.box([])));
  console.log(size(Maker.shared([])), size(Maker.lent([])));
  console.log(maybe?.box([]).value.length, none?.box([]).value.length);
  console.log(size(o.box([])), size(lit.box([])));
  console.log(b.own(), Below.own());
  const later = b.box(null);
  later.value = "later";
  console.log(later.value);
  const [name, pair] = new LongShelf("s").pair([]);
  pair.value.push(4);
  console.log(name, pair.value);
}
main();
