function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check, show: () => "shown" };
function helper(x) {
  return table.check(x);
}
const Code = { A: 0, B: 1 };
function both(x) {
  if (x > 10) throw Code.B;
  return helper(x);
}
function via(x) {
  return both(x);
}
try {
  console.log(via(1));
  via(11);
} catch (e) {
  console.log("caught", e);
}
