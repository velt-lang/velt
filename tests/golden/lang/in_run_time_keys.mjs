class Base {
  x = 1;
  m() {
    return this.x;
  }
}

class Sub extends Base {
  y;
  get g() {
    return 2;
  }
  static s() {
    return 3;
  }
}

class Square {
  side = 2;
  area() {
    return this.side * this.side;
  }
}

class Circle {
  r = 1;
  area() {
    return 3 * this.r * this.r;
  }
}

const E = { A: "a", B: "zz" };

function has(k, o) {
  return k in o;
}

const KEYS = ["x", "y", "m", "g", "s", "side", "r", "area", "a", "b", "toString", "constructor", "__proto__", "name", "label", "z", "", "1"];

function row(label, has) {
  const out = [];
  for (const k of KEYS) {
    if (has(k)) {
      out.push(k);
    }
  }
  console.log(label, out.join(","));
}

function key(k) {
  console.log("key", k);
  return k;
}

function obj(b) {
  console.log("object");
  return b;
}

const base = new Base();
const sub = new Sub();
row("base", (k) => k in base);
row("sub", (k) => k in sub);
const shapes = [new Square(), new Circle()];
for (const s of shapes) {
  row("shape", (k) => k in s);
}
const full = { a: 1, b: "x" };
const part = { a: 1 };
row("full", (k) => k in full);
row("part", (k) => k in part);
const plain = { name: "a" };
const labeled = { name: "b", label: "B" };
row("plain", (k) => k in plain);
row("labeled", (k) => k in labeled);
const u = new Square();
row("union", (k) => k in u);
console.log(key("x") in obj(base));
const n = 1;
console.log(n in base, n in full);
const k = "m";
console.log(k in sub);
console.log(has(E.A, full), has(E.B, full));
const lit = "b";
console.log(lit in full, lit in part);
