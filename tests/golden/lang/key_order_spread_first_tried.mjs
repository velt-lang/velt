// Node twin of key_order_spread_first_tried.velt.

function gp(p, o) {
  return { ...p, ...o, a: 1 };
}

const o = { w: 1, t: 2 };
console.log(JSON.stringify(gp({ a: 3, b: 1 }, o)));

function pick(f) {
  return f(1);
}
console.log(pick((n) => JSON.stringify(gp({ a: n, c: n }, { w: 1, t: 2 }))));

console.log([1, 2].map((n) => gp({ a: n, d: "x" }, { w: n, t: 2 })).map((x) => JSON.stringify(x)).join());

function late(x = gp({ a: 5, e: true }, { w: 7, t: 8 })) {
  return JSON.stringify(x);
}
console.log(late(), late());

class Box {
  constructor(v) {
    this.v = v;
  }
  with(p) {
    return { ...this.v, ...p, a: 9 };
  }
}
const made = [3].map((n) => new Box({ a: n, f: n }).with({ w: 1, t: 2 }));
console.log(JSON.stringify(made));

function first(xs, f) {
  return f(xs[0]);
}
console.log(JSON.stringify(first([1], (n) => first([n], (m) => gp({ g: m, a: m }, { w: m, t: n })))));

function asked() {
  return asks({ a: 1, h: 2 });
}
function asks(p) {
  return gp(p, { w: 4, t: 3 });
}
console.log(JSON.stringify(asked()));

function whole(p, q) {
  const r = { ...p, ...q };
  return r;
}
console.log(JSON.stringify([whole({ a: 1, i: 3 }, { w: 1, t: 2 })].map((x) => ({ ...x }))));
