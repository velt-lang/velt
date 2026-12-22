// Node twin of any_eq_read_order.velt.
let flag = true;
const flip = () => {
  flag = false;
  return true;
};

let s = "a";
const ch = () => {
  s = "b";
  return "a";
};

let o = { k: 1 };
const swap = () => {
  const old = o;
  o = { k: 2 };
  return old;
};

let t = "x".repeat(40);
const drop = () => {
  const old = t;
  t = 0;
  return old;
};

let u = "y".repeat(40);
const clear = () => {
  u = null;
  return "y".repeat(40);
};

function main() {
  console.log(flag === flip(), flag);
  console.log(s === ch(), s == ch(), s);
  console.log(o === swap(), o.k);
  console.log(t === drop(), t);
  console.log(u === clear(), u);
  u = "y".repeat(40);
  console.log(u == clear(), u !== null);
}
main();
