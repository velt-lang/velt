// Node twin of value_of_operators.velt.
class Money {
  constructor(cents) {
    this.cents = cents;
  }
  cents;
  valueOf() {
    return this.cents;
  }
}
class Euro extends Money {
  toString() {
    return `${this.cents / 100} EUR`;
  }
}
class Version {
  constructor(text) {
    this.text = text;
  }
  text;
  valueOf() {
    return this.text;
  }
}
const a = new Money(5);
const b = new Euro(250);
console.log(+a, -a, +b, a < b, a > b, a <= a, b >= a, `${b}`);
console.log(
  new Version("a") < new Version("b"),
  +new Version("12"),
  new Version("9") < new Version("10")
);
console.log(a < 6, 6 < a, b > 249.5, new Version("7") > 6);
console.log([b, a, new Money(30)].sort((x, y) => +x - +y).map(Number));
class Temp {
  constructor(degrees) {
    this.degrees = degrees;
  }
  degrees;
  asked = [];
  [Symbol.toPrimitive](hint) {
    this.asked.push(hint);
    return hint === "string" ? "warm" : this.degrees;
  }
}
const cold = new Temp(-3);
const warm = new Temp(20);
console.log(cold < warm, +warm, -cold, warm >= 20, `${warm}`, warm.asked);
class Loud {
  constructor(n) {
    this.n = n;
  }
  n;
  valueOf() {
    order.push(`ask ${this.n}`);
    return this.n;
  }
}
const order = [];
const first = new Loud(1);
const change = () => {
  order.push("right");
  first.n = 9;
  return new Loud(5);
};
console.log(first < change(), order);
const day = /* @__PURE__ */ new Date(1e3);
console.log(day > 999, 1e3 < day, day <= a, day < /* @__PURE__ */ new Date(2e3), +day);
class Box {
  constructor(value) {
    this.value = value;
  }
  value;
  valueOf() {
    return String(this.value).length;
  }
}
const most = (xs) => xs.reduce((p, q) => p > q ? p : q);
console.log(most([new Box("aa"), new Box("aaaa"), new Box("a")]).value);
