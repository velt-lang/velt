// Node twin of tests/golden/lang/any_generator_destructure_defaults.velt.
function* g() {
  try {
    yield 1;
    yield undefined;
    yield [5];
    yield undefined;
    yield undefined;
  } finally {
    console.log("closed");
  }
}
function* two() {
  try {
    yield 7;
    yield undefined;
  } finally {
    console.log("two closed");
  }
}
const top = two();
const [t1, t2 = t1 + 1] = top;
console.log("top", t1, t2);
function main() {
  const h = g();
  const [a, b = a, [c], d = c * 2, f = () => a + d] = h;
  console.log(a, b, c, d, f());
  let x = 0;
  let y = 0;
  const k = two();
  [x, y = x] = k;
  console.log(x, y);
  // A closure in a default of a `let` pattern reads and writes the one binding.
  const lh = g();
  let [la, lf = () => la] = lh;
  la = 5;
  console.log("f", lf());
  const lk = two();
  let [lb, lw = () => {
    lb = 7;
    return 0;
  }] = lk;
  lw();
  console.log("b", lb);
}
main();
