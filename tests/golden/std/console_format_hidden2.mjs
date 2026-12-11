// The Node twin of tests/golden/std/console_format_hidden2.velt: `console.log("%o", x)` for a
// class's accessors, typed arrays and regexes, and `%o` in a format string known when it runs.
// Run it with Node 26: Node 22 writes a typed array's buffer as `ArrayBuffer { byteLength: n }`,
// where Velt follows Node 26's `[byteLength]` (a change of presentation only).

class A {
  get a1() {
    return 1;
  }
  set a2(v) {}
  get a3() {
    return 1;
  }
  set a3(v) {}
  method() {
    return 2;
  }
}

class B extends A {
  constructor() { super(); this.y = 1; }
  get b1() {
    return 1;
  }
}

class C extends B {
  get c1() {
    return 1;
  }
}

class D {
  get d() {
    return 1;
  }
}

class E {
  constructor() { this.z = 3; }
}

// Accessors: after the fields, the class's own first; methods are not shown.
console.log("%o", new C());
console.log("%o", [new C()]);
console.log("%o", { a: { b: { c: { e: new D() } } } });
console.log("%o", { a: { b: { c: { d: { e: new D() } } } } });
console.log([[[new D()]]]);
console.log("%o", new D());
console.log("%o", new E());
// Without `%o` they stay hidden.
console.log("%O", new C());
console.log(new C(), new D());

// Typed arrays.
console.log("%o", new Uint8Array([1, 2]));
console.log("%o", new Float64Array(0));
console.log("%o", { a: new Int16Array([5]) });
console.log("%o", new Uint8Array(new ArrayBuffer(8), 2, 3));
console.log("%o", [[[[new Uint8Array(1)]]]]);
console.log("%o", [[[[[new Uint8Array(1)]]]]]);
console.log("%o", new Float32Array([0.5, -0, 3]));
const counts = new Uint16Array(106);
for (let i = 0; i < 106; i++) {
  counts[i] = i * 7;
}
console.log("%o", counts);
console.log("%o", counts.subarray(0, 105));
console.log("%O", new Uint8Array([1, 2]));
console.log(new Uint8Array([1, 2]), [new Int32Array(0)]);

// Regexes: the text at any depth, `[lastIndex]` within the depth limit.
console.log("%o", /a/g);
console.log("%o", { r: /a/ });
const r = /x/g;
r.lastIndex = 3;
console.log("%o", [r]);
console.log("%o", [[[[/four/]]]]);
console.log("%o", [[[[[/deep/]]]]]);
console.log("%O", /b/);
console.log({ r: /a/ });
class R extends RegExp {}
console.log("%o", new R("q"));
console.log(new R("q"));

// A format string known only when the program runs.
function line() {
  return "%o|%O";
}
console.log(line(), [1, { a: [2] }], [1]);
console.log(line(), [[[[[1]]]]], [[[[[1]]]]]);
console.log(line(), "s", "s");
console.log(line(), new C(), new Uint8Array([9]));

// Accessors of the nearest three classes only: Node walks three prototypes.
class A0 {
  get a0() {
    return 0;
  }
}
class A1 extends A0 {
  get a1() {
    return 1;
  }
}
class A2 extends A1 {
  get a2() {
    return 2;
  }
}
class A3 extends A2 {
  get a3() {
    return 3;
  }
}
class A4 extends A3 {
  get a4() {
    return 4;
  }
}
console.log("%o", new A1());
console.log("%o", new A2());
console.log("%o", new A3());
console.log("%o", new A4());

// An accessor named like a field of the instance is not listed.
class ShadowBase {
  get x() {
    return 1;
  }
  get y() {
    return 2;
  }
}
class Shadow extends ShadowBase {
  x = 5;
}
console.log("%o", new Shadow());
