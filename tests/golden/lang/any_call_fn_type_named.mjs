function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check, show: () => "shown" };
function helper(x) {
  return table.check(x);
}
function both(x) {
  if (x > 10) throw new TypeError("big");
  return helper(x);
}
const g = both;
for (const x of [1, 11]) {
  try {
    console.log(g(x));
  } catch (e) {
    console.log("caught", `${e}`);
  }
}
