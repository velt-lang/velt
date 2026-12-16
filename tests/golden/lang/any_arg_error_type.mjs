// A value held as `any` passed for a function parameter whose `throws` is a type parameter
// (`apply<E>`, an array's `forEach<E>`): the function it holds throws when called, as in
// JavaScript, and the call throws that, so the caller's `catch` gets it (#4856). A typed
// argument still infers its own error type. Any expression of type `any` is such a value: a
// name, an element, a call's result, a conditional, a cast.
class LookupError extends Error {}

const lookup = (key) => {
  if (key === "one") return 1;
  throw new LookupError(`no ${key}`);
};
const held = lookup;
const hs = [lookup];
function make() {
  return lookup;
}
const flag = hs.length > 0;

function apply(f, x) {
  return f(x);
}

try {
  console.log(apply(held, "one"), apply(held, "a"));
} catch (e) {
  console.log("apply", e.message, e instanceof LookupError);
}
try {
  ["one", "b"].forEach(held);
} catch (e) {
  console.log("forEach", e.message);
}
for (const [name, f] of [
  ["element", () => apply(hs[0], "d")],
  ["call", () => apply(make(), "e")],
  ["conditional", () => apply(flag ? held : held, "f")],
  ["cast", () => apply(held, "g")],
]) {
  try {
    console.log(f());
  } catch (e) {
    console.log(name, e.message);
  }
}
try {
  ["h"].forEach(hs[0]);
} catch (e) {
  console.log("forEach element", e.message);
}
try {
  console.log(apply(lookup, "c"));
} catch (e) {
  console.log("typed", e.message);
}
