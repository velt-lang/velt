// Node twin of any_constructor_one_object.velt: prints its .out.

function kind(v) {
  return v.constructor;
}

class Shape {
  static make() {
    return new Shape();
  }
}

await null;
const all = [
  {},
  [],
  1,
  "a",
  true,
  () => 1,
  Promise.resolve(1),
  new Map (),
  new Set (),
  new Date(0),
  new Error("e"),
  new TypeError("t"),
  /a/,
  new Shape(),
];
console.log(all.map((v) => kind(v) === kind(v)).join());

const seen = new Map ();
for (const v of [...all, ...all, [1], { a: 1 }, 2, false]) {
  seen.set(kind(v), (seen.get(kind(v)) ?? 0) + 1);
}
console.log(seen.size, [...seen.values()].join());
console.log(all.map((v) => kind(v).name).join());
console.log(kind([1]) === kind([]), kind({}) === kind({ a: 1 }), kind([]) === kind({}));
