// The Node twin of tests/golden/lang/object_freeze_iface_value.velt; its .out is what Node 22
// prints.
const CELL = Symbol("cell");

function isCell(v) {
  return !!v && v[CELL] === true;
}

const INERT = (() => {
  const cell = {
    state: "idle",
    value: null,
    match(f) {
      return f();
    },
  };
  Object.defineProperty(cell, CELL, { value: true });
  return Object.freeze(cell);
})();

function ready(n) {
  const r = {
    state: "ready",
    value: n,
    match(f) {
      return f() + n;
    },
  };
  return Object.freeze(r);
}

const r = ready(4);
console.log(INERT.state, INERT.value, isCell(INERT), INERT.match(() => 2));
console.log(r.state, r.value, isCell(r), r.match(() => 2));
