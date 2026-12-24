// A name a pattern binds for an object that holds only numbers or booleans is that object (#5638):
// a write through the name is seen in what the pattern took apart, and the other way round. Each
// case has a type of its own: one that is kept or compared elsewhere is right for that reason.
function declared(x) {
  const { a } = x;
  a.z1 = 5;
  console.log("const", x.a.z1);
}

function reverse(x) {
  const { a } = x;
  x.a.z2 = 5;
  console.log("reverse", a.z2);
}

function param({ a }) {
  a.z3 = 5;
}

function letBound(x) {
  let { a } = x;
  a.z4 = 5;
  console.log("let", x.a.z4);
}

function nested(x) {
  const {
    b: { a },
  } = x;
  a.z5++;
  a.z5 += 3;
  console.log("nested", x.b.a.z5, a.z5);
}

function flag(x) {
  const { a } = x;
  a.on = !a.on;
  console.log("boolean", x.a.on);
}

// The name keeps its object when the field gets another one.
function replaced(x) {
  const { a } = x;
  a.z6 = 2;
  x.a = { z6: 9 };
  console.log("replaced", a.z6, x.a.z6);
  a.z6 = 3;
  console.log("replaced", a.z6, x.a.z6);
}

function replacedThrough(x) {
  const { a } = x.p;
  const q = x.p;
  q.a = { z7: 9 };
  a.z7++;
  console.log("replaced through a name", a.z7, x.p.a.z7);
}

function put(x) {
  x.a = { z8: 9 };
}

function replacedInCall(x) {
  const { a } = x;
  put(x);
  a.z8++;
  console.log("replaced in a call", a.z8, x.a.z8);
}

function looped(x) {
  const { a } = x;
  for (let i = 0; i < 3; i++) {
    const before = x.a.z9;
    a.z9 = 5 + i;
    console.log("loop", before, x.a.z9);
  }
}

function captured(x) {
  const { a } = x;
  return () => {
    a.z10++;
    return x.a.z10;
  };
}

function twoNames(x) {
  const { a, b } = x;
  const swap = a.z11;
  a.z11 = b.z11;
  b.z11 = swap;
  console.log("two names", x.a.z11, x.b.z11);
}

function numbers(x) {
  const { n, a } = x;
  x.n = 7;
  a.z12 = n;
  console.log("number", n, x.n, x.a.z12);
}

function pair(x) {
  const {
    p: [first, n],
  } = x;
  first.z13 = 5;
  x.p[1] = 8;
  console.log("tuple", x.p[0].z13, n);
}

function tupleItself(x) {
  const { p } = x;
  p[0] = 5;
  x.p[1] = 6;
  console.log("tuple itself", x.p, p);
}

class Point {
  at = { z14: 1 };

  move() {
    const { at } = this;
    at.z14 = 5;
    console.log("this", this.at.z14);
  }
}

class Still {
  static at = { a: { z15: 1 } };

  static move() {
    const { a } = Still.at;
    a.z15 = 5;
    console.log("static", Still.at.a.z15);
  }
}

async function awaited(x) {
  const { a } = x;
  await Promise.resolve();
  a.z16 = 5;
  await Promise.resolve();
  console.log("async", x.a.z16);
}

function* yielded(x) {
  const { a } = x;
  yield x.a.z17;
  a.z17 = 5;
  yield x.a.z17;
}

                                                                     

function narrowed(x) {
  const s = x.s;
  if (s.kind === "dot") {
    const { at } = s;
    at.z18 = 5;
    if (x.s.kind === "dot") {
      console.log("union", x.s.at.z18);
    }
  }
}

const top = { a: { z19: 1 } };
const { a: named } = top;

function later() {
  named.z19 = 5;
  console.log("module", top.a.z19);
  top.a.z19 = 6;
  console.log("module", named.z19);
}

function fromElement(xs) {
  const { a } = xs[1];
  a.z20 = 5;
  console.log("element", xs[1].a.z20);
  xs[1] = { a: { z20: 9 } };
  a.z20++;
  console.log("element", xs[1].a.z20, a.z20);
}

function callbacks(xs) {
  xs.forEach(({ a }) => {
    a.z21 += 4;
  });
  console.log("callback", xs[0].a.z21);
}

function bump(p) {
  p.z22++;
}

function givenAway(x) {
  const { a } = x;
  bump(a);
  bump(a);
  console.log("argument", x.a.z22);
}

function optional(x) {
  const { a } = x;
  if (a !== undefined) {
    a.z23 = 5;
  }
  console.log("optional", x.a?.z23);
}

async function main() {
  declared({ a: { z1: 1 } });
  reverse({ a: { z2: 1 } });
  const given = { a: { z3: 1 } };
  param(given);
  console.log("parameter", given.a.z3);
  letBound({ a: { z4: 1 } });
  nested({ b: { a: { z5: 1 } } });
  flag({ a: { on: false } });
  replaced({ a: { z6: 1 } });
  replacedThrough({ p: { a: { z7: 1 } } });
  replacedInCall({ a: { z8: 1 } });
  looped({ a: { z9: 1 } });
  const next = captured({ a: { z10: 1 } });
  console.log("closure", next(), next());
  twoNames({ a: { z11: 1 }, b: { z11: 2 } });
  numbers({ n: 1, a: { z12: 1 } });
  pair({ p: [{ z13: 1 }, 2] });
  tupleItself({ p: [1, 2] });
  new Point().move();
  Still.move();
  for (const n of yielded({ a: { z17: 1 } })) {
    console.log("generator", n);
  }
  narrowed({ s: { kind: "dot", at: { z18: 1 } } });
  later();
  fromElement([{ a: { z20: 1 } }, { a: { z20: 2 } }]);
  callbacks([{ a: { z21: 1 } }]);
  givenAway({ a: { z22: 1 } });
  optional({ a: { z23: 1 } });
  await awaited({ a: { z16: 1 } });
}

main();
