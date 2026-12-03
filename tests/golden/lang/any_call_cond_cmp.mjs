// Node twin of any_call_cond_cmp.velt: the same program with its types removed.
function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check, show: () => "shown" };
function helper(x) {
  return table.check(x);
}

function order(desc) {
  const zs = [2, 3, 1];
  zs.sort(desc ? (a, b) => helper(b) - helper(a) : (a, b) => helper(a) - helper(b));
  return zs.join(",");
}

console.log(order(true));
console.log(order(false));
try {
  table.check(-1);
} catch (e) {
  console.log("caught", `${e}`);
}
