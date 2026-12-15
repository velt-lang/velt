// Node twin of any_glue_computed_key.velt.
class Box {
  constructor(v) {
    this.v = v;
  }
  m(n) {
    return n == 0 ? 0 : f([this.v], n - 1) + 1;
  }
}

function f(x, n) {
  const a = new Box(x);
  return a.v === undefined ? 0 : n;
}

const o = {
  k() {
    return 5;
  },
};
const key = "k";
console.log(f(1, 3), o[key]());
