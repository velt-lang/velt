// The Node twin of tests/golden/lang/object_freeze_iface_brand_other.velt; its .out is what
// Node 22 prints.
const CELL = Symbol("cell");

export const IDLE = (() => {
  const cell = {
    state: "idle",
    value: null,
    match(arms) {
      return arms.idle?.();
    },
    refresh: () => "idle",
  };
  Object.defineProperty(cell, CELL, { value: true });
  return Object.freeze(cell);
})();

function engine(v) {
  const st = { s: "ready", d: v };
  const impl = {
    get state() {
      return st.s;
    },
    get value() {
      return st.d;
    },
    match(arms) {
      return arms.ready(st.d);
    },
    refresh: () => "engine",
  };
  Object.defineProperty(impl, CELL, { value: true });
  return impl;
}

function isCell(v) {
  return !!v && v[CELL] === true;
}

function kind(x) {
  return typeof x;
}

function write(o, k, v) {
  try {
    o[k] = v;
    console.log("wrote", k);
  } catch (e) {
    console.log("threw", k, e instanceof TypeError);
  }
}

const e = engine(3);
console.log(e.state, e.value, isCell(e), isCell(IDLE));
console.log(e.match({ ready: (v) => "ready " + v }), IDLE.match({ idle: () => "idle", ready: (v) => "r" }));
console.log(kind(IDLE), kind(e));
write(IDLE, "refresh", () => "x");
write(e, "refresh", () => "y");
console.log(IDLE.refresh(), e.refresh());
