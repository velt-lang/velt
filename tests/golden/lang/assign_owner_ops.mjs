// `q.v = ops.f(i)` with `f` a field of an object literal a module's `const` holds: the object `q`
// names before the call gets the value when a function put in the field later assigns `q`: by the
// constant's own name, another name of it, an `any`, a function (#5584). Each case has an object
// type of its own, as one that is replaced changes how all of its type are stored.
// Node twin: assign_owner_ops.mjs.
// check: no leaks
                                

const plain = (i) => (i * 3) % 11;

function put(o, f) {
  o.f = f;
}

const written = { f: plain };
let qWritten = { v: 1, a: 2 };

function writtenRun() {
  let t = 0;
  for (let i = 1; i < 4; i++) {
    qWritten.v = written.f(i);
    t = t * 7 + qWritten.v * 3 + qWritten.a;
  }
  return t;
}

console.log("written", writtenRun());
written.f = (i) => {
  qWritten = { v: 100, a: i };
  return i;
};
console.log("written", writtenRun());

const named = { f: plain };
let qNamed = { v: 1, b: 2 };

function namedRun() {
  let t = 0;
  for (let i = 1; i < 4; i++) {
    qNamed.v = named.f(i);
    t = t * 7 + qNamed.v * 3 + qNamed.b;
  }
  return t;
}

console.log("named", namedRun());
const other = named;
other.f = (i) => {
  qNamed = { v: 100, b: i };
  return i;
};
console.log("named", namedRun());

const nested = { in: { f: plain } };
let qNested = { v: 1, c: 2 };

function nestedRun() {
  let t = 0;
  for (let i = 1; i < 4; i++) {
    qNested.v = nested.in.f(i);
    t = t * 7 + qNested.v * 3 + qNested.c;
  }
  return t;
}

console.log("nested", nestedRun());
const inner = nested.in;
inner.f = (i) => {
  qNested = { v: 100, c: i };
  return i;
};
console.log("nested", nestedRun());

const whole = { in: { f: plain } };
let qWhole = { v: 1, d: 2 };

function wholeRun() {
  let t = 0;
  for (let i = 1; i < 4; i++) {
    qWhole.v = whole.in.f(i);
    t = t * 7 + qWhole.v * 3 + qWhole.d;
  }
  return t;
}

console.log("whole", wholeRun());
whole.in = {
  f: (i) => {
    qWhole = { v: 100, d: i };
    return i;
  },
};
console.log("whole", wholeRun());

const dynamic = { f: plain };
let qDynamic = { v: 1, e: 2 };

function dynamicRun() {
  let t = 0;
  for (let i = 1; i < 4; i++) {
    qDynamic.v = dynamic.f(i);
    t = t * 7 + qDynamic.v * 3 + qDynamic.e;
  }
  return t;
}

console.log("dynamic", dynamicRun());
const loose = dynamic;
loose.f = (i) => {
  qDynamic = { v: 100, e: i };
  return i;
};
console.log("dynamic", dynamicRun());

const passed = { f: plain };
let qPassed = { v: 1, f: 2 };

function passedRun() {
  let t = 0;
  for (let i = 1; i < 4; i++) {
    qPassed.v = passed.f(i);
    t = t * 7 + qPassed.v * 3 + qPassed.f;
  }
  return t;
}

console.log("passed", passedRun());
put(passed, (i) => {
  qPassed = { v: 100, f: i };
  return i;
});
console.log("passed", passedRun());

const listed = { f: plain };
let qListed = { v: 1, g: 2 };

function listedRun() {
  let t = 0;
  for (let i = 1; i < 4; i++) {
    qListed.v = listed.f(i);
    t = t * 7 + qListed.v * 3 + qListed.g;
  }
  return t;
}

console.log("listed", listedRun());
for (const o of [listed]) {
  o.f = (i) => {
    qListed = { v: 100, g: i };
    return i;
  };
}
console.log("listed", listedRun());

// A field that is never written, one the function in it assigns the object, and one below another.
const kept = { plain, deep: { plain } };
let qKept = { v: 1, y: 2 };
const swaps = {
  swap(i) {
    qSwap = { v: 100, z: i };
    return i;
  },
};
let qSwap = { v: 1, z: 2 };

function keptRun() {
  let t = 0;
  for (let i = 1; i < 4; i++) {
    qKept.v = kept.plain(i) + kept.deep.plain(i);
    if (i === 2) {
      qKept = { v: 0, y: 5 };
    }
    qSwap.v = swaps.swap(i);
    t = t * 7 + qKept.v + qKept.y + qSwap.v + qSwap.z;
  }
  return t;
}

console.log("kept", keptRun());
