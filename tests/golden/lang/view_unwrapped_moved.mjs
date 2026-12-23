const item = (n) => ({
  name: "item " + n,
  n,
  on: false,
});
const nothing = () => null;
const copy = JSON.parse(
  JSON.stringify({
    name: "copy",
    n: 0,
  }),
);
console.log(copy);
function flags(o) {
  const p = new Proxy(
    {
      o,
    },
    {},
  );
  return p["o"].on;
}
console.log(
  flags({
    on: true,
  }),
);
function record() {
  const r = {};
  r["a"] = item(1);
  const unused = r["a"];
  r["b"] = item(2);
  const b = r["b"];
  b.n = 20;
  console.log(r["b"].n, b === r["b"]);
  delete r["b"];
  console.log(b, [r["a"], r["a"]].length);
}
record();
const seen = Reflect.get(
  {
    o: item(3),
  },
  "o",
);
console.log(seen.n);
function moved(x) {
  const o = x;
  const p = o;
  console.log(p === null);
}
function listed(x) {
  const o = x;
  return [o];
}
function wrapped(x) {
  const o = x;
  const w = {
    value: o,
  };
  return w;
}
function thrice(x) {
  const o = x;
  const p = o;
  const q = o;
  const all = [p, q, o];
  console.log(all.length, p === q);
}
function assigned(x) {
  let o = x;
  let p = o;
  o = null;
  p = p;
  console.log(p === null);
  o = item(4);
  p = o;
  console.log(p);
}
function kept(x) {
  const o = x;
  const p = o;
  return () => p === null;
}
async function awaited(x) {
  const o = x;
  await null;
  const p = o;
  await null;
  return p;
}
for (const make of [nothing, () => item(5)]) {
  moved(make());
  console.log(listed(make())[0] === null);
  console.log(wrapped(make()).value === null);
  thrice(make());
  assigned(make());
  console.log(kept(make())());
  console.log((await awaited(make())) === null);
}
