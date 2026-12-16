function hold(p) {
  return p;
}

const s = { x: 1, y: 2 };
const v = hold(s);
const k = ["y", "z"];
const a = v.x;
const b = v["y"];
const c = v[k[0]];
const d = v[k[1]];
console.log(a, b, c, d);
