// What a function or a member throws that an `any` holds reaches the `catch` around the call or the
// read, whichever way the `any` got it: std's functions and classes, the program's classes by a field,
// a result, a base class or an element, a getter, a callback, and an error's own members.
const caught = (name, run) => {
  try {
    console.log(name, "gave", String(run()));
  } catch (e) {
    console.log(name, "threw", e instanceof Error ? `${e.name}: ${e.message}` : String(e));
  }
};

// Std's.
const parse = JSON.parse;
caught("parse", () => parse("[1,2]"));
caught("parse", () => parse("[x]").length);
const map = new Map([["a", 1]]);
caught("map", () => map.get("a"));
caught("map", () =>
  map.forEach((v) => {
    throw new RangeError(`each ${v}`);
  }));

// The program's classes.
class Part {
  constructor(n) { this.n = n; }
  check() {
    if (this.n > 1) {
      throw new TypeError(`part ${this.n}`);
    }
    return this.n;
  }
  get size() {
    if (this.n > 2) {
      throw new RangeError(`size ${this.n}`);
    }
    return this.n;
  }
}

class Whole {
  part = new Part(2);
  parts() {
    return [new Part(1), new Part(3)];
  }
}

class Base {
  run() {
    return "base";
  }
}

class Sub extends Base {
  run() {
    throw new Error("sub");
  }
}

const whole = new Whole();
caught("field", () => whole.part.check());
caught("result", () => whole.parts()[0].check());
caught("result", () => whole.parts()[1].check());
caught("getter", () => whole.parts()[1].size);
const bases = [new Base(), new Sub()];
const base = bases;
caught("base", () => base[0].run());
caught("base", () => base[1].run());

class Told extends Error {
  tell() {
    throw new Error(`told ${this.message}`);
  }
}
try {
  throw new Told("it");
} catch (e) {
  const held = e;
  caught("error", () => held.tell());
}
