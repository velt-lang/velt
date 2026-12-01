function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check, show: () => "shown" };
function helper(x) {
  return table.check(x);
}
class MyErr extends Error {
  items = [1, 2, 3];
  kind = "b";
  constructor(m) {
    super(m);
  }
}
function both(x) {
  if (x > 10) throw new MyErr("my");
  return helper(x);
}
try {
  console.log(both(1));
  both(11);
} catch (e) {
  console.log(e.items.map((i) => i * 2).join());
}
try {
  both(11);
} catch (e) {
  switch (e.kind) {
    case "a":
      console.log("A");
      break;
    case "b":
      console.log("B");
      break;
  }
}
try {
  both(11);
} catch (e) {
  console.log(e.message.split("").map((c) => c + "!").join(""));
}
