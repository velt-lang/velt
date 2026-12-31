// A call's type arguments from the properties of an object literal (#7462): a type only a property gives, and the
// errors of several functions in one literal, whichever of them throws.
function g(s) {
  return s.one;
}
function h(s) {
  return s.one;
}
class Mine extends Error {}
async function good() {
  return "good";
}
async function fails() {
  throw new Mine("mine");
}
async function both(o) {
  return (await o.f()) + (await o.g());
}
async function show(o) {
  try {
    return await both(o);
  } catch (e) {
    return `${e instanceof Mine} ${e.message}`;
  }
}

console.log(g({ n: () => 1, one: 5 }) + 1, g({ n: () => 1, one: "s" }).length, g({ one: [1, 2], n: () => 2 }).length);
console.log(h({ n: () => 1, one: 5 }) + 1, h({ n: () => 1, one: { a: 1 } }).a);
console.log(await show({ f: good, g: good }));
console.log(await show({ f: good, g: fails }));
console.log(await show({ f: fails, g: good }));
console.log(await show({ f: good, g: () => fails() }));
console.log(await show({ f: () => fails(), g: fails }));
