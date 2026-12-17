// The Node twin of tests/golden/lang/object_freeze_generic_literal.velt; its .out is what Node 22
// prints.
function make(v) {
  const cell = { value: v, ready: true };
  return Object.freeze(cell);
}

function show(o) {
  return JSON.stringify(o);
}

const c = make(3);
const s = make("x");
console.log(c.value, c.ready, s.value);
console.log(show(c), show(s));
const other = { value: 1, ready: false };
console.log(Object.isFrozen(c), Object.isFrozen(s), Object.isFrozen(other));
