// Casts from `any` of generators that throw nothing, in a program that holds one that throws as an
// `any` too: the same object, with every kind of value, and cast twice; and one that throws, cast
// twice, whose error is caught (#5864).
// Node twin: any_as_generator_calm.mjs.
// check: no leaks
function* throwing() {
  yield 1;
  throw new RangeError("boom");
}

function* texts() {
  yield "a";
  yield "b".repeat(40);
}

function* options() {
  yield null;
  yield 2;
}

function* flags() {
  yield true;
  yield false;
}

function* objects() {
  yield { a: 1 };
}

function* arrays() {
  yield ["x", "y"];
}

function* mixed() {
  yield 1;
  yield "one";
}

function* closing() {
  try {
    yield 1;
    yield 2;
  } finally {
    console.log("closed");
  }
}

const twice = throwing();
const typed = (twice);
try {
  for (const v of typed) {
    console.log(v);
  }
} catch (e) {
  console.log("caught", (e).message);
}

function again(h) {
  try {
    for (const v of h) {
      console.log(v);
    }
  } catch (e) {
    console.log("caught again", (e).message);
  }
}

const passed = throwing();
again(passed);

const t = texts();
const o = options();
const f = flags();
const b = objects();
const r = arrays();
const m = mixed();
for (const v of t) {
  console.log(v);
}
for (const v of o) {
  console.log(v);
}
for (const v of f) {
  console.log(v);
}
for (const v of b) {
  console.log(v.a);
}
for (const v of r) {
  console.log(v.join());
}
for (const v of m) {
  console.log(typeof v, v);
}
const same = texts();
console.log((same) === (same));

const c = closing();
for (const v of c) {
  console.log(v);
  break;
}
console.log("after", c.next().done);
const either = texts();
const u = either;
if (typeof u !== "string") {
  console.log(u.next().value, either.next().value);
}

async function* later() {
  yield 1;
  throw new RangeError("later");
}

async function* calm() {
  yield "first";
  yield "second";
}

async function main() {
  const x = later();
  try {
    for await (const v of (x)) {
      console.log(v);
    }
  } catch (e) {
    console.log("caught", (e).message);
  }
  const y = calm();
  console.log((y) === (y));
  for await (const v of y) {
    console.log(v);
  }
}

main();
