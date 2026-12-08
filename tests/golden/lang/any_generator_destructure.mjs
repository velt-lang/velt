// Node twin of tests/golden/lang/any_generator_destructure.velt.
function* nums(n) {
  for (let i = 0; i < n; i++) yield i;
}

function* closing() {
  try {
    yield 1;
    yield 2;
    yield 3;
  } finally {
    console.log("closed");
  }
}

function take(h) {
  const [a, b] = h;
  console.log("take", a, b);
}

function main() {
  const h = nums(3);
  const [x, y] = h;
  console.log(x, y);
  console.log(h.next().value);
  const c = closing();
  const [a] = c;
  console.log(a);
  const short = nums(1);
  const [p, q] = short;
  console.log(p, q);
  const arr = [7, 8, 9];
  const [m, n] = arr;
  console.log(m, n);
  const e = closing();
  e.next();
  const [] = e;
  console.log("marker");
  console.log("after", e.next().done);
  take([5, 6]);
  take(closing());
}

main();
