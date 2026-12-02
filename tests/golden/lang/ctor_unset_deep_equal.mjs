// The Node twin of tests/golden/lang/ctor_unset_deep_equal.velt (the same program without its
// types; `toEqual` as `isDeepStrictEqual`).
import { isDeepStrictEqual as deepEqual } from "node:util";

class Box {
  constructor(v) {
    this.v = v;
  }
}

class Sq {
  constructor(s) {
    this.s = s;
  }
  area() {
    return this.s;
  }
}

const done = [];
let outer = null;

function check(ok) {
  if (!ok) throw new Error("toEqual");
}

let armed = false;

function probe(a) {
  if (!armed) {
    return;
  }
  if (outer === null) {
    outer = a;
    new A(1);
    return;
  }
  const o = outer;
  armed = false;
  console.log("unset, unset:", deepEqual(o, a), deepEqual([o], [a]));
  check(deepEqual(o, a));
  if (done.length > 0) {
    const set = done[0];
    console.log("set, unset:", deepEqual(set, a), deepEqual(a, set));
    console.log("in arrays:", deepEqual([set], [a]), deepEqual([a], [a]));
    const m1 = new Map([["k", a]]);
    const m2 = new Map([["k", set]]);
    console.log("in maps:", deepEqual(m1, m2), deepEqual(m1, m1));
    check(!deepEqual(a, set));
    check(!deepEqual([set], [a]));
    console.log("toEqual: unset differs from set");
  }
}

class A {
  box;
  m;
  shape;
  constructor(v) {
    probe(this);
    this.box = new Box(v);
    this.m = new Map([["k", new Box(v)]]);
    this.shape = new Sq(v);
  }
}

class B extends A {
  c;
  constructor(v) {
    super(v);
    this.c = new Box(v);
  }
}

const first = new A(1);
done.push(first);
armed = true;
new A(1);
console.log("both set:", deepEqual(first, new A(1)));
const b1 = new B(5);
console.log("subclass set:", deepEqual(b1, new B(5)), deepEqual(b1, first));
