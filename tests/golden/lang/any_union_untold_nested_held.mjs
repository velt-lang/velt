function held(v) {
  return v;
}

function maybe(v) {
  return v;
}

function nullable(v) {
  return v;
}

function show(i) {
  return "n" in i ? `x${i.n}` : `y${i.s}`;
}

function main() {
  const x = { t: "a", n: 4 };
  const h = { inner: x };
  console.log(show(held(h).inner));
  const m = maybe({ name: "m" });
  console.log(m.name, m.inner === undefined);
  const z = nullable({ name: "z", inner: null });
  console.log(z.name, z.inner === null);
}

main();
