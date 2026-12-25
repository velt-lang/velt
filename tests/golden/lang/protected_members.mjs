// Node twin of protected_members.velt.
class Shape {
  name = "shape";
  describe() {
    return `${this.name}: ${this.area()}${this.unit}`;
  }
  bigger(o) {
    return this.area() > o.area();
  }
}
class Square extends Shape {
  constructor(side) {
    super();
    this.side = side;
    this.name = "square";
  }
  side;
  unit = "m2";
  area() {
    return this.side * this.side;
  }
  same(o) {
    return this.side === o.side && this.area() === o.area();
  }
}
class Cube extends Square {
  area() {
    return 6 * super.area();
  }
  get edge() {
    const f = () => this.side;
    return f();
  }
}
console.log(new Square(2).describe(), new Cube(2).describe(), new Cube(3).area(), new Cube(4).edge);
console.log(new Square(2).bigger(new Cube(1)), new Square(2).same(new Cube(2)), new Square(2).same(new Square(2)));
console.log(new Square(2), JSON.stringify(new Square(3)), Object.keys(new Square(3)).join());
class Counter {
  static made = 0;
  static next() {
    return ++Counter.made;
  }
  static get total() {
    return this.made;
  }
  #id = Counter.next();
  get id() {
    return this.#id;
  }
  set id(v) {
    this.#id = v;
  }
  get label() {
    return "#" + this.id;
  }
  set label(v) {
    this.#id = v.length;
  }
}
class Named extends Counter {
  constructor(name, count) {
    super();
    this.name = name;
    this.count = count;
    this.id += 100;
  }
  name;
  count;
  static fresh() {
    return super.next() + this.next();
  }
  rename(n2) {
    this.label = n2;
    this.name = n2;
    return this;
  }
  take(o) {
    const { name, count } = o;
    return `${this.id} ${name} ${count ?? "none"} ${o["name"]}`;
  }
}
const n = new Named("a", 3);
console.log(n.label, n.take(new Named("b")), Named.fresh(), Counter.total, n.rename("four").label);
class Box {
  items = [];
  async load(x) {
    return this.items.push(x);
  }
  *each() {
    yield* this.items;
  }
}
class Boxes extends Box {
  async all(...xs) {
    for (const x of xs) await this.load(x);
    return [...this.each()].join("+") + this.items.length;
  }
}
console.log(await new Boxes().all(4, 5));
class Text {
  words = ["x", "y"];
}
class Page extends Text {
  reader() {
    class Reader {
      constructor(from) {
        this.from = from;
      }
      from;
      last() {
        return this.from.words[1];
      }
    }
    return new Reader(this).last();
  }
}
console.log(new Page().reader());
class Parser {
  read(x) {
    return typeof x === "string" ? x + "!" : x + 1;
  }
}
class Deep extends Parser {
  go() {
    return this.read("a") + this.read(1);
  }
}
console.log(new Deep().go());
class Range2 {
  lo = 1;
  hits = [];
  twice(n2) {
    return n2 * 2;
  }
}
class Reads extends Range2 {
  opt(o) {
    return `${o?.lo} ${o?.twice(3)}`;
  }
  gen(o) {
    return o.lo + o.twice(4);
  }
  narrow(o) {
    return o instanceof Reads ? o.lo : -1;
  }
  writes() {
    this.lo++;
    this.lo += 2;
    this.hits.push(5, 6);
    this.hits[0] = 7;
    const { lo, hits: [first] } = this;
    return [lo, first, ...this.hits.map((n2) => this.twice(n2))].join();
  }
}
const rd = new Reads();
console.log(rd.opt(), rd.opt(rd), rd.gen(rd), rd.narrow(new Range2()), rd.narrow(rd), rd.writes());
function half() {
  return this.side / 2;
}
console.log(half.call(new Square(8)));
class AppError extends Error {
  constructor(message, detail = "none") {
    super(message);
    this.detail = detail;
  }
  detail;
  code = 5;
  show() {
    return `${this.code} ${this.detail} ${this.message}`;
  }
}
class FileError extends AppError {
  code = 6;
}
console.log(new FileError("gone").show(), new AppError("bad", "why").show());
class Point {
  constructor(q = "q") {
    this.q = q;
  }
  q;
  y = 2;
  z = [3];
}
const p = new Point();
const { y, ...rest } = p;
console.log({ ...p }, JSON.stringify({ ...p, y: 5 }), Object.assign({}, p), y, rest);
console.log(Object.assign({ w: 1 }, p), Object.keys({ ...p }), Object.keys(rest).length);
