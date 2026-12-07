function outer() {
  function inner() {
    return inner;
  }
  return inner;
}

function counter() {
  function tick(n) {
    return n > 0 ? tick(n - 1) : () => tick;
  }
  return tick;
}

function keep() {
  const out = [];
  function self() {
    return self;
  }
  out.push(self);
  out.push(self);
  return out;
}

function main() {
  console.log(outer() === outer());
  const a = outer();
  console.log(a === a, (a)() === a);
  const t1 = counter();
  const t2 = counter();
  console.log(t1 === t2, t1(2)() === t1, t2(0)() === t2);
  const k = keep();
  console.log(k[0] === k[1], k[0]() === k[0], keep()[0] === k[0]);
}

main();
