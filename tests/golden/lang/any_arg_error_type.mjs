// A value held as `any` passed for a function parameter whose `throws` is a type parameter
// (`apply<E>`, an array's `forEach<E>`): the function it holds throws when called, as in
// JavaScript, and the call throws that, so the caller's `catch` gets it (#4856). A typed
// argument still infers its own error type.
class LookupError extends Error {}

const lookup = (key) => {
  if (key === "one") return 1;
  throw new LookupError(`no ${key}`);
};
const held = lookup;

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
try {
  console.log(apply(lookup, "c"));
} catch (e) {
  console.log("typed", e.message);
}
