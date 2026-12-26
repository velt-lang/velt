// Node twin of bounds_met_by_generic_bounds.velt.
function f(t) {
  return t.n;
}
function g(t) {
  return f(t);
}
function k(t) {
  return g(t);
}
console.log(k({ n: 1 }));
function tagText(t) {
  return t.n;
}
function tagNumber(t) {
  return tagText(t) + 1;
}
function up(t, d) {
  t.n++;
  return d === 0 ? t.n : up(t, d - 1);
}
function upFrom(t) {
  return up(t, 2);
}
class C {
  n = 5;
}
console.log(tagNumber(new C()), upFrom(new C()));
function num(t) {
  return t.v + 1;
}
function wideNum(t) {
  return num(t) + t.w;
}
function mark(t) {
  t.v = t.v + "?";
}
function wideMark(t) {
  mark(t);
  return t.v;
}
class Q {
  v = 4;
  w = 5;
}
class P {
  v = "p";
  w = 5;
}
class Box {
  constructor(v, w) {
    this.v = v;
    this.w = w;
  }
  v;
  w;
}
class Decl {
  constructor(v, w) {
    this.v = v;
    this.w = w;
  }
  v;
  w;
}
console.log(wideNum(new Q()), wideMark(new P()));
console.log(wideNum(new Box(1, 2)), wideMark(new Box("b", 2)));
console.log(wideNum(new Decl(3, 2)), wideMark(new Decl("d", 2)));
function first(t) {
  return t.a;
}
function both(t) {
  t.b = first(t);
  return t.b;
}
function mixed(t) {
  return first(t) + t.b;
}
class S {
  a = "a";
  b = "b";
}
class M {
  a = "m";
  b = 7;
}
console.log(both(new S()), mixed(new M()));
function len(t) {
  return t.items.length;
}
function pushOne(t) {
  t.items.push(1);
  return len(t);
}
class L {
  items = [];
  w = 1;
}
class D {
  items = [];
  w = 1;
}
console.log(pushOne(new L()), pushOne(new D()), pushOne({ items: [1, 2], w: 0 }));
function text(t) {
  return String(t.v) + String(t.u);
}
function textOf(t) {
  return text(t) + t.w;
}
function textOfNum(t) {
  return text(t) + t.w;
}
class O {
  v = 3;
  u = "s";
  w = 1;
}
class OG {
  v = void 0;
  u = "g";
  w = 1;
}
console.log(textOf(new O()), textOfNum(new O()), textOfNum(new OG()));
console.log(textOf(new OG()));
function apply(t, x) {
  return t.f(x);
}
function applyList(t, x) {
  return apply(t, [x]);
}
const twice = { f: (x) => x.concat(x), w: 1 };
console.log(applyList(twice, 4).join(" "));
class Repo {
  constructor(items) {
    this.items = items;
  }
  items;
  idOf = (t) => t.id;
  ids() {
    return this.items.map(this.idOf);
  }
}
console.log(new Repo([{ id: 7, s: "x" }, { id: 8, s: "y" }]).ids().join(" "));
