function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check, show: () => "shown" };
function helper(x) {
  return table.check(x);
}
function both(x) {
  if (x > 10) throw new RangeError("big " + x);
  return helper(x);
}
class S {
  get(x) {
    return both(x);
  }
}
const s = new S();
console.log(s.get(1));
try {
  s.get(11);
} catch (e) {
  console.log("bound", `${e}`);
}
try {
  table.check(-1);
} catch (e) {
  console.log("caught", `${e}`);
}
