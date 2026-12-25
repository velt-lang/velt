// Node twin of kept_callback_through_choice.velt.
class Cell {
  constructor(get) {
    this.get = get;
  }
  get;
  read() {
    return this.get();
  }
}
function asserted(from) {
  return new Cell(from);
}
function handsOn(from) {
  return asserted(from);
}
function overloaded(from) {
  return new Cell(typeof from === "function" ? from : from.get);
}
function either(first, second, one) {
  return new Cell(one ? first : second);
}
function pass(first, second, one) {
  return either(first, second, one);
}
function twice(from) {
  const c = new Cell(from);
  return c.read() + from();
}
function passTwice(from) {
  return twice(from);
}
const loose = [];
function keepLoose(value) {
  loose.push({ value });
}
function handLoose(value, none) {
  keepLoose(none ? null : value);
}
const arrow = (from) => new Cell(from);
function toArrow(from) {
  return arrow(from);
}
class List {
  fns = [];
  add(f) {
    this.fns.push(f);
  }
  all() {
    return this.fns.map((f) => f()).join(" ");
  }
}
function addTo(r, f) {
  r.add(f);
}
function make(v) {
  return [
    handsOn(() => v + "1"),
    overloaded(() => v + "2"),
    overloaded({ get: () => v + "3" }),
    pass(() => v + "4", () => v + "5", v.length > 1),
    pass(() => v + "6", () => v + "7", v.length < 1)
  ];
}
function nested(v) {
  return overloaded(() => overloaded(() => v));
}
function fill(r, v) {
  addTo(r, () => v + "8");
  r.add(() => v + "9");
}
const name = "n" + [1, 2].length;
const cells = make(name);
function more(v) {
  handLoose(() => v + "a", v === "");
  return toArrow(() => v + "b");
}
const last = more(name);
const list = new List();
fill(list, name);
const deep = nested(name);
const noise = Array.from({ length: 50 }, (_, i) => "x".repeat(i));
console.log(cells.map((c) => c.read()).join(" "), noise.length);
console.log(deep.read().read(), list.all());
console.log(passTwice(() => name + "!"));
const held = loose[0].value;
console.log(typeof held === "function" ? held() : "none", last.read());
