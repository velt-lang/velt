function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check, show: () => "shown" };
function helper(x) {
  return table.check(x);
}
for (const desc of [true, false]) {
  const zs = [1, 3, 2];
  zs.sort(desc ? (a, b) => helper(b) - helper(a) : (a, b) => helper(a) - helper(b));
  console.log(zs.join(","));
}
const pick = (n) => (n > 0 ? (a, b) => helper(a) - helper(b) : null);
console.log([3, 1, 2].sort(pick(1) ?? ((a, b) => a - b)).join(","));
