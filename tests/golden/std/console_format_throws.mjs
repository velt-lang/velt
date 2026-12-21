// The Node twin of tests/golden/std/console_format_throws.velt: `%j` of a value `JSON.stringify`
// throws for reaches the `catch`.
class Bad {
  toJSON() {
    throw new Error("bad toJSON");
  }
}

function fmt(s) {
  return s;
}

const f = fmt("%j");
const bad = new Bad();
try {
  console.log(f, bad);
} catch (e) {
  console.log("caught", e.message);
}
const big = { n: 1n };
try {
  console.log(f, big);
} catch (e) {
  console.log("caught", e instanceof TypeError, e.message);
}
const nested = [{ b: new Bad() }];
try {
  console.log(f, nested);
} catch (e) {
  console.log("caught", e.message);
}
const loop = { a: 1, self: null, b: new Bad() };
loop.self = loop;
try {
  console.log(f, loop);
} catch (e) {
  console.log("caught", e.message);
}
try {
  console.log("%j", bad);
} catch (e) {
  console.log("caught literal", e.message);
}
try {
  console.log("%j", big);
} catch (e) {
  console.log("caught literal", e.message);
}
try {
  console.log("%j", new Bad());
} catch (e) {
  console.log("caught typed", e.message);
}
const ok = { ok: true };
console.log(fmt("%s %j"), "after", ok);
