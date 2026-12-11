// Node twin of any_literal_this_value_generic.velt.
function g(x) {
  const a = x;
  return a;
}
const v = g({ n: 3, m() { return this.n; } });
console.log(v.m.call(v));
const xs = [g({ n: 4, m() { return this.n; } })];
console.log(xs[0].m.call(xs[0]));
