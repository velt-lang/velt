// The Node twin of tests/golden/lang/ctor_unset_union.velt: its .out is what Node 22 prints.
// A field of a union type with a class, `Map` or function in it that a method reads before the
// constructor assigns it is `undefined`, as in JavaScript: printed and through `any`
// (#4191). Then it holds what it is given, whichever member that is.
class Box {
  v;
  constructor(v) {
    this.v = v;
  }
}

class Parts {
  u;
  m;
  f;
  s;

  constructor(n) {
    this.show("before");
    this.u = n === 0 ? "text" : new Box(n);
    this.show("one");
    this.m = n === 0 ? "none" : new Map([["n", n]]);
    this.f = n === 0 ? 0 : () => n;
    this.s = n;
    this.u = this.u instanceof Box ? this.u : this.u + "!";
    console.log(this.sum());
  }

  show(when) {
    const any = this;
    console.log(when, any.u, any.u === undefined);
  }

  sum() {
    const u = typeof this.u === "string" ? this.u : this.u.v;
    const m = typeof this.m === "string" ? this.m : this.m.get("n");
    const f = typeof this.f === "number" ? this.f : this.f();
    return `${u} ${m} ${f} ${this.s}`;
  }
}
new Parts(0);
new Parts(5);

class Base {
  constructor() {
    this.hello();
  }
  hello() {
    console.log("base");
  }
}

// The base's constructor runs while the subclass's own field is unassigned.
class Sub extends Base {
  held;
  constructor(b) {
    super();
    this.held = b;
    this.hello();
  }
  hello() {
    const any = this;
    console.log("sub", any.held);
  }
}
new Sub("s");
new Sub(new Box(1));

// Of a type parameter that is such a union.
class Slot {
  value;
  seen;
  constructor(v, seen) {
    this.seen = seen;
    this.look();
    this.value = v;
    this.look();
  }
  look() {
    const any = this;
    this.seen.push(any.value);
  }
}
const seen = [];
new Slot("a", seen);
new Slot(new Box(2), seen);
new Slot(3, seen);
console.log(seen.length, seen[0], seen[1], seen[2], seen[3], seen[5]);

// A constructor that throws first leaves nothing behind.
class Fails {
  u;
  constructor(b) {
    this.check(b);
    this.u = b;
  }
  check(b) {
    if (b.v > 1) {
      throw new Error("no " + b.v);
    }
  }
}
try {
  new Fails(new Box(1));
  new Fails(new Box(2));
} catch (e) {
  console.log(e.message);
}
