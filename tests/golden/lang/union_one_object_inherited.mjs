// One object under two members of a union (#5379), where the class inherits its interface from a
// class above it: one level, two levels, an interface that extends another, an abstract class
// between, a generic base, and through a function's type parameter and a `switch`.
import { isDeepStrictEqual as deepEqual } from "node:util";

class Dog {
  constructor(name) {
    this.name = name;
  }
  call() {
    return this.name;
  }
}

class Puppy extends Dog {}

class Tiny extends Puppy {}

const p = new Puppy("rex");
const pet = p;
const xs = [p];
xs.push(pet);
console.log("one", xs[0] === xs[1], xs.lastIndexOf(p), new Set(xs).size);
const m = new Map([[p, 1]]);
console.log("map", m.get(pet), m.has(new Puppy("rex")), deepEqual(xs[0], xs[1]));

const t = new Tiny("t");
const ts = [t, t, new Tiny("t")];
console.log("two", ts[0] === ts[1], ts[0] === ts[2], ts.lastIndexOf(t), new Set(ts).size);

class X {
  constructor(n) {
    this.n = n;
  }
  id() {
    return this.n;
  }
  deep() {
    return this.n * 2;
  }
}

class Y extends X {}

const y = new Y(3);
const yb = [y, y];
const yd = [y, y];
const all = [y, y, y];
console.log("extends", yb[0] === yb[1], yd[0] === yd[1], new Set(yb).size, new Set(yd).size);
console.log("extends", all[0] === all[1], all[1] === all[2], all[0] === all[2], new Set(all).size);

class Shape {
  id() {
    return this.area();
  }
}

class Round extends Shape {}

class Circle extends Round {
  constructor(r) {
    super();
    this.r = r;
  }
  area() {
    return this.r * this.r;
  }
}

const c = new Circle(2);
const cs = [c, c];
const rs = [c, c];
console.log("abstract", cs[0] === cs[1], rs[0] === rs[1], new Set(cs).size, new Set(rs).size);

class Holder {
  constructor(v) {
    this.v = v;
  }
  id() {
    return 1;
  }
}

class NumHolder extends Holder {}

class AnyHolder extends Holder {}

const nh = new NumHolder(1);
const ns = [nh, nh];
const ah = new AnyHolder ("a");
const as = [ah, ah];
console.log("generic", ns[0] === ns[1], as[0] === as[1], new Set(ns).size, new Set(as).size);

function both (a, b) {
  const list = [a];
  list.push(b);
  return list[0] === list[1] && new Set(list).size === 1;
}

console.log("param", both(y, y), both(nh, nh), both(y, new Y(3)));

function pick(w, k) {
  switch (w) {
    case k:
      return "same";
    default:
      return "other";
  }
}

console.log("switch", pick(p, pet), pick(pet, p), pick(p, "rex"), pick(p, new Puppy("rex")));
