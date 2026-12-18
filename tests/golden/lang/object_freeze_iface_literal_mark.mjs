// The Node twin of tests/golden/lang/object_freeze_iface_literal_mark.velt; its .out is what
// Node 22 prints.
const CELL = Symbol("cell");

export const IDLE = (() => {
  const cell = {
    state: "idle",
    value: null,
    match(arms) {
      return arms.idle?.();
    },
    refresh: () => "refreshed",
  };
  Object.defineProperty(cell, CELL, { value: true });
  return Object.freeze(cell);
})();

function ready(n) {
  return {
    state: "ready",
    value: n,
    match(arms) {
      return arms.ready(n);
    },
    refresh: () => "again",
  };
}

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

function write(o, k, v) {
  try {
    o[k] = v;
    console.log("wrote", k);
  } catch (e) {
    console.log("threw", k, e instanceof TypeError);
  }
}

function writeRefresh(o) {
  try {
    o.refresh = () => "named";
    console.log("wrote refresh");
  } catch (e) {
    console.log("threw refresh", e instanceof TypeError);
  }
}

write(IDLE, "refresh", () => "x");
writeRefresh(IDLE);
console.log(IDLE.state, IDLE.value, IDLE.refresh(), isCell(IDLE));
console.log(IDLE.match({ idle: () => "idle arm", ready: (v) => "ready arm" }));

// A value of the interface nothing froze is written.
const r = ready(2);
write(r, "refresh", () => "changed");
console.log(r.state, r.value, r.refresh(), isCell(r));
writeRefresh(r);
console.log(r.refresh(), r.match({ ready: (v) => "ready " + v }));
const e = engine(3);
console.log(e.state, e.value, e.refresh(), isCell(e));
