// The Node twin of tests/golden/lang/define_property_brand_union.velt; its .out is what Node 22
// prints.
const CELL = Symbol("cell");

function isCell(v) {
  return !!v && v[CELL] === true;
}

const idle = (() => {
  const cell = {
    state: "idle",
    value: null,
    match(f) {
      return f();
    },
  };
  Object.defineProperty(cell, CELL, { value: true });
  return cell;
})();

function ready(n, branded) {
  const cell = {
    state: "ready",
    value: n,
    match(f) {
      return f() + n;
    },
  };
  if (branded) {
    Object.defineProperty(cell, CELL, { value: true });
  }
  return cell;
}

const r = ready(2, true);
const plain = ready(3, false);
console.log(idle.state, isCell(idle), CELL in idle, idle.match(() => 1));
console.log(r.state, r.value, isCell(r), isCell(plain), CELL in plain, r.match(() => 1));
console.log(isCell({}), isCell(null));
