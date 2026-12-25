// An object of a subclass held as its base class and cast through `any` to an object type
// (#5492): the object type views the one object, so a write reaches it.

class Base {
  cry() {
    return "b";
  }
}

class Sub extends Base {
  n = 1;
}

class Deep extends Sub {
  name = "d";
}

class Other extends Base {
  m = 5;
}

class Shape {
}

class Square extends Shape {
  constructor(n) {
    super();
    this.n = n;
  }
  area() {
    return this.n * this.n;
  }
}

class Holder {
  constructor(v) {
    this.v = v;
  }
}

class NumHolder extends Holder {
  n = 7;
}

const s = new Sub();
const b = s;
const p = b;
p.n = 3;
console.log("one", s.n, p.n, b.cry());

const d = new Deep();
const asBase = d;
const asSub = d;
const x = asBase;
const y = asSub;
x.name = "e";
y.n = 9;
console.log("two", d.name, d.n, x.n, y.name, x === y);

const sq = new Square(2);
const shape = sq;
const q = shape;
q.n = 4;
console.log("abstract", sq.area(), shape.area(), q.n);

const nh = new NumHolder(1);
const h = nh;
const r = h;
r.n = 8;
console.log("generic", nh.n, r.n, h.v);

const all = [new Sub(), new Deep(), new Other()];
for (const e of all) {
  if (e instanceof Sub) {
    const v = e;
    v.n += 1;
    console.log("loop", e.n, v.n);
  } else {
    console.log("loop", (e).m);
  }
}

const held = s;
const again = held;
again.n = 11;
console.log("same", s.n, p.n, held === s, again === p);
