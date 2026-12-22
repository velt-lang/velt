// A class's `[Symbol.toPrimitive]` returning an object: Node's `TypeError`, which a `catch` of
// the same function catches, for a template literal and a string `+` (#5385).
class Obj {
  [Symbol.toPrimitive](hint) {
    return {};
  }
}
function g(o) {
  try {
    return `${o}`;
  } catch (e) {
    return "caught " + String(e);
  }
}
function h(o) {
  try {
    return "x" + o;
  } catch (e) {
    return "caught " + String(e);
  }
}
console.log(g(new Obj()), h(new Obj()));
