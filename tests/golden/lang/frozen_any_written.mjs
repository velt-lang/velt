// A write through `any` to a frozen object (#2623): the write glue tests the object's frozen
// mark, leaves the field as it was and throws Node's `TypeError`, which a `catch` of the writing
// function takes. An object of the same type that isn't frozen is written; so is a key known
// only at run time, and a frozen object reached through an `any` array.
const f = Object.freeze({ a: 1, b: "x" });
const x = f;
try {
  x.a = 2;
  console.log("wrote");
} catch (e) {
  console.log(e instanceof TypeError, e.message);
}
console.log(f.a);

const g = { a: 1, b: "x" };
const items = [f, g];
for (const it of items) {
  try {
    it.b = "y";
    console.log("wrote", it.b);
  } catch (e) {
    console.log("refused", e.message);
  }
}

function setKey(o, k, v) {
  try {
    o[k] = v;
    return "ok";
  } catch (e) {
    return e.message;
  }
}
console.log(setKey(f, "a", 5), setKey(g, "a", 5));
console.log(f.a, f.b, g.a, g.b);
console.log(Object.isFrozen(f), Object.isFrozen(g));
