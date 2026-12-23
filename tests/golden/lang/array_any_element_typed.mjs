// An array literal with an `any` element, used as a `string[]` (#4427): it is the same array on
// both sides, so each sees what the other writes, and an element that is no string is a `TypeError`
// where the array is converted. Node checks nothing there: its last line is `no error w,1,q`.
const one = 1;
const str = "s";

function count(xs) {
  return xs.length;
}

function add(xs) {
  xs.push("q");
  xs[0] = "w";
}

function make(v) {
  return ["x", v];
}

function same(xs, ys) {
  return xs === ys;
}

function returned() {
  const a = ["x", str];
  a.push("e");
  return a;
}

class Box {
  xs = [];
}

function main() {
  const a = ["x", str];
  add(a);
  console.log(count(a), a.join(), a[1] === str, count(["x", str]), returned().join());
  const b = make(str);
  add(b);
  console.log(b.join(), count(make(str)), same(b, b), ((xs) => xs.length)(b));
  const box = new Box();
  box.xs = b;
  b.push("n");
  box.xs.push("m");
  console.log(b.join(), box.xs.join());
  const c = b;
  c.push("k");
  const record = { k: b };
  add(record.k);
  console.log(b.length, record.k.join());
  const typed = ["x", str];
  console.log(typed.join("+"));

  const n = ["x", one];
  try {
    add(n);
    console.log("no error", n.join());
  } catch (e) {
    console.log("refused", n.join());
  }
}

main();
