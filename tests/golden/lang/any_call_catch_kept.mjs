// Node twin of any_call_catch_kept.velt.
function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check };
class MyErr extends Error {
  items = [1, 2, 3];
  constructor(m) {
    super(m);
  }
}
function both(x) {
  if (x > 10) throw new MyErr("my");
  return table.check(x);
}
const thrower = () => {
  throw new MyErr("via any");
};

try {
  both(11);
} catch (e) {
  console.log(e.items.map((i) => i * 2).join());
}
try {
  table.check(-1);
} catch (e) {
  console.log("caught", e instanceof RangeError, e.message);
}
try {
  both(1);
  thrower();
} catch (e) {
  console.log("kept", e.items.map((i) => i + 1).join(), e.message);
}
