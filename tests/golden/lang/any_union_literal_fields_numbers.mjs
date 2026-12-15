function held(v) {
  return v;
}

function listed(v) {
  return v;
}

function show(i) {
  return i.t === 1 ? `one${i.n}` : `two${i.s}`;
}

function main() {
  const a = { t: 2, s: "q" };
  console.log(show(held({ inner: a }).inner));
  const b = { t: 1.0, n: 4 };
  console.log(show(held({ inner: b }).inner));
  const half = 0.5;
  const c = { t: half + half, n: 5 };
  const items = [c, a, b];
  console.log(listed({ items: items }).items.map(show).join(","));
}

main();
