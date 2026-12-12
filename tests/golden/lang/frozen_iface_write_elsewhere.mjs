// A write through an interface reaches only objects of types converted to it (#2623): a frozen
// object converted to `any` is never one here, so the program runs as in Node, where the writes
// go to other objects. A class implementing the interface, object literals made as it or as an
// interface extending it, and a function with properties (a callable interface) are written.
class D {
  aborted = false;
  n = 3;
  check() { return "d"; }
}

const fz = Object.freeze({ aborted: false, check: () => "ok" });
const held = fz;
const fv = Object.freeze({ value: 1, b: "x" });
const heldValue = fv;

function flip(s) { s.aborted = true; }
function patch(m, k, f) {
  const existing = m.get(k);
  if (existing) {
    existing.value = f;
  }
}

const d = new D();
const lit = { aborted: false, check: () => "lit" };
const sub = { aborted: false, check: () => "sub", extra: 2 };
flip(d);
flip(lit);
flip(sub);
const m = new Map();
const inv = Object.assign((e) => console.log("call", e), { value: (x) => console.log("old", x) });
m.set("a", inv);
patch(m, "a", (x) => console.log(x));
// A map converted back from `any` is the same map (its exact class), not a view of its entries.
const anyMap = m;
const back = anyMap;
console.log(held.aborted, fz.check(), d.aborted, lit.aborted, sub.aborted, sub.extra);
console.log(heldValue.b, fv.value, m.size, back.size);
inv(1);
inv.value("new");
