// Node twin of tests/golden/lang/proxy_typed_field_fallback.velt.
class SigxError extends Error {}

const state = new Proxy(
  { name: "a" },
  {
    get(t, k, r) {
      if (k === "nope") {
        throw new SigxError("read " + String(k));
      }
      return Reflect.get(t, k, r);
    },
  },
);
console.log(state.name);

class Pt {
  constructor(x) {
    this.x = x;
  }
}

function byX(a, b) {
  return a.x - b.x;
}

function byName(a, b) {
  return a.name < b.name ? -1 : a.name > b.name ? 1 : 0;
}

const pts = [new Pt(2), new Pt(1)];
pts.sort(byX);
console.log(pts.map((p) => p.x).join(","));
const named = [state, { name: "0" }];
named.sort(byName);
console.log(named.map((p) => p.name).join(","));
