function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check, show: () => "shown" };
function helper(x) {
  return table.check(x);
}
class MyErr {
  v;
  constructor(v) {
    this.v = v;
  }
}
function both(x) {
  if (x > 20) throw new MyErr("s");
  if (x > 10) throw new MyErr(x);
  return helper(x);
}
function via(x) {
  return both(x);
}
for (const x of [1, 11, 21]) {
  try {
    console.log(via(x));
  } catch (e) {
    if (e instanceof MyErr) console.log("caught", e.v);
  }
}
