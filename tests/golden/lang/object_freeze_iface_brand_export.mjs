// The Node twin of tests/golden/lang/object_freeze_iface_brand_export.velt; its .out is what
// Node 22 prints.
const CELL = Symbol("cell");

export const IDLE = (() => {
  const cell = {
    state: "idle",
    match(arm) {
      return arm + ": idle";
    },
  };
  Object.defineProperty(cell, CELL, { value: true });
  return Object.freeze(cell);
})();

function isCell(v) {
  return !!v && v[CELL] === true;
}

console.log(IDLE.state, IDLE.match("now"), isCell(IDLE), isCell({}));
