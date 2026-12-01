// The Node twin of tests/golden/lang/new_class_through_any.velt; its .out is what Node 22 prints.
class Point {
  constructor(x, label) {
    this.x = x;
    this.label = label;
  }
  show() {
    return `${this.label}(${this.x})`;
  }
}
class Point3 extends Point {
  z = 3;
}
class Plain {
  n = 9;
}
class Box {
  constructor(v) {
    this.v = v;
  }
}
class Strict {
  constructor(n) {
    if (n < 0) {
      throw new RangeError("negative");
    }
  }
}
const log = [];
function arg(v) {
  log.push(String(v));
  return v;
}
function make(c, a, b) {
  return new c(arg(a), arg(b));
}
function viaNested(c) {
  function inner() {
    try {
      const v = new c(1, "nested");
      return String(v instanceof Point);
    } catch (e) {
      return String(e);
    }
  }
  return inner();
}
function main() {
  const P = Point;
  const p = new P(1, "p");
  console.log(p.show(), p instanceof Point, p.constructor === Point);
  const q = make(Point3, 2, "q");
  console.log(q.show(), q.z, q instanceof Point3, q instanceof Point);
  console.log(log.join(","));
  const pl = Plain;
  console.log(new pl().n);
  const B = Box;
  console.log(new B("boxed").v);
  const S = Strict;
  new S(1);
  try {
    new S(-1);
  } catch (e) {
    console.log(e instanceof RangeError, e.message);
  }
  console.log(viaNested(Point), viaNested(Plain), viaNested(7));
  const arrow = (n) => n;
  try {
    new arrow(1);
  } catch (e) {
    console.log(e instanceof TypeError, e.message);
  }
  const o = {
    m() {
      return 1;
    },
  };
  try {
    new o.m();
  } catch (e) {
    console.log(String(e));
  }
  console.log("end");
}
main();
