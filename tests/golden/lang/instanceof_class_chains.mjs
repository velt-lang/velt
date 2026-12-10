// Node twin of instanceof_class_chains.velt: the same program with its types removed.
class A {
  name() {
    return "A";
  }
}
class B extends A {
  name() {
    return "B";
  }
}
class C extends B {
  name() {
    return "C";
  }
}
class D extends C {
  name() {
    return "D";
  }
}
class E extends D {
  name() {
    return "E";
  }
}
class B2 extends A {
  name() {
    return "B2";
  }
}
class C2 extends B2 {
  name() {
    return "C2";
  }
}
class Lone {
  name() {
    return "Lone";
  }
}

function tests(x) {
  const bits = [
    x instanceof A,
    x instanceof B,
    x instanceof C,
    x instanceof D,
    x instanceof E,
    x instanceof B2,
    x instanceof C2,
  ];
  return bits.map((b) => (b ? "1" : "0")).join("");
}

function viaInterface(n) {
  const bits = [n instanceof A, n instanceof C, n instanceof E, n instanceof C2, n instanceof Lone];
  return bits.map((b) => (b ? "1" : "0")).join("");
}

class D5 extends E {}
class D6 extends D5 {}
class D7 extends D6 {}
class D8 extends D7 {}
class D9 extends D8 {}
class D10 extends D9 {}

function deep(x) {
  const bits = [
    x instanceof C,
    x instanceof D7,
    x instanceof D8,
    x instanceof D9,
    x instanceof D10,
  ];
  return bits.map((b) => (b ? "1" : "0")).join("");
}

class AppError extends Error {
  constructor(message) {
    super(message);
    this.name = "AppError";
  }
}
class DeepError extends AppError {
  constructor(message) {
    super(message);
    this.name = "DeepError";
  }
}
class OtherError extends TypeError {}

function kinds(e) {
  const bits = [
    e instanceof Error,
    e instanceof AppError,
    e instanceof DeepError,
    e instanceof TypeError,
    e instanceof OtherError,
    e instanceof RangeError,
  ];
  return bits.map((b) => (b ? "1" : "0")).join("");
}

function thrown(k) {
  if (k == 0) {
    throw new DeepError("deep");
  }
  if (k == 1) {
    throw new OtherError("other");
  }
  if (k == 2) {
    throw new RangeError("range");
  }
  throw new AppError("app");
}

function main() {
  const all = [new A(), new B(), new C(), new D(), new E(), new B2(), new C2()];
  for (const x of all) {
    console.log(x.name(), tests(x), viaInterface(x));
  }
  console.log("Lone", viaInterface(new Lone()));
  const deeps = [new B(), new E(), new D7(), new D8(), new D9(), new D10(), new C2()];
  for (const x of deeps) {
    console.log("deep", deep(x), viaInterface(x));
  }
  const errors = [
    new Error("plain"),
    new AppError("app"),
    new DeepError("deep"),
    new TypeError("type"),
    new OtherError("other"),
    new RangeError("range"),
  ];
  for (const e of errors) {
    console.log(e.message, kinds(e));
  }
  for (let k = 0; k < 4; k++) {
    try {
      thrown(k);
    } catch (e) {
      if (e instanceof AppError) {
        console.log("caught app", e.message, e instanceof DeepError);
      } else if (e instanceof TypeError) {
        console.log("caught type", e.message, e instanceof OtherError);
      } else if (e instanceof Error) {
        console.log("caught error", e.message);
      }
    }
  }
  const anys = [new A(), new C(), new E(), new C2()];
  for (const v of anys) {
    console.log(v.name(), v instanceof B, v instanceof D);
  }
}

main();
