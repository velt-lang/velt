// Node twin of setter_type_from_getter.velt.
class Vec {
  constructor(x = 0, y = 0) {
    this.x = x;
    this.y = y;
  }
  x;
  y;
  get len() {
    return Math.hypot(this.x, this.y);
  }
  set len(l) {
    const k = l / this.len;
    this.x *= k;
    this.y *= k;
  }
  get flat() {
    return this.y === 0;
  }
  set flat(f) {
    if (f) this.y = 0;
  }
  get text() {
    return this.x + ", " + this.y;
  }
  set text(t2) {
    const [x, y] = t2.split(",").map(Number);
    this.x = x;
    this.y = y;
  }
}
const v = new Vec(3, 4);
v.len = 10;
console.log(v, v.len, v.flat);
v.len += 5;
v.flat = true;
console.log(v, v.text);
v.text = "1, 2";
console.log(v, v.text);
class Temp {
  celsius = 20;
  static #unit = "C";
  get f() {
    return this.celsius * 9 / 5 + 32;
  }
  set f(v2) {
    this.celsius = (v2 - 32) * 5 / 9;
  }
  get radius() {
    return -this.celsius % 7;
  }
  set radius(v2) {
    this.celsius = Math.PI > 3 ? v2 : 0;
  }
  get warmer() {
    return this.celsius > 0 ? this.celsius : -this.celsius;
  }
  set warmer(v2) {
    this.celsius = v2 + 1;
  }
  static get unit() {
    return `\xB0${Temp.#unit}`;
  }
  static set unit(u) {
    Temp.#unit = u.toUpperCase();
  }
}
const t = new Temp();
t.f = 212;
console.log(t.f, t.warmer, t.radius);
t.radius = -3;
t.f++;
console.log(t.f.toFixed(3), t.warmer.toFixed(3));
t.warmer *= 2;
Temp.unit = "k";
console.log(t.warmer.toFixed(3), Temp.unit);
class Round {
  constructor(r2) {
    this.r = r2;
  }
  r;
  get area() {
    return Math.PI * this.r ** 2;
  }
  set area(a) {
    this.r = Math.sqrt(a / Math.PI);
  }
}
const r = new Round(2);
r.area /= 4;
console.log(r);
function two() {
  return 2;
}
class Inferred {
  constructor(item) {
    this.item = item;
  }
  item;
  x = two();
  #list = [1, 2].map((n) => `${n}`);
  names = /* @__PURE__ */ new Map([["a", 1]]);
  big = BigInt(1);
  get v() {
    return this.x;
  }
  set v(n) {
    this.x = n;
  }
  get list() {
    return this.#list;
  }
  set list(l) {
    this.#list = l;
  }
  get map() {
    return this.names;
  }
  set map(m) {
    this.names = m;
  }
  get large() {
    return this.big;
  }
  set large(b) {
    this.big = b * BigInt(2);
  }
  get held() {
    return this.item;
  }
  set held(i2) {
    this.item = i2;
  }
}
const i = new Inferred("s");
i.v = 5;
i.v += 1;
i.list = [...i.list, "3"];
i.map = /* @__PURE__ */ new Map([["b", 2]]);
i.large = BigInt(4);
i.held = "t";
console.log(i.v, i.list, i.map, i.large, i.held);
