
// #2838: indexing a value of a type parameter bounded by string.
function first (x) {
  return x[0];
}

// #2446: a value narrowed to never, indexed, spread, destructured and tested with `in`.
function never_uses(x) {
  if (typeof x === "string") return "s";
  if (typeof x === "number") return "n";
  const y = x;
  const a = [...y];
  const { b } = y;
  console.log(y[0], a, b, "a" in y);
  return "never";
}

function main() {
  console.log(first("ab"), first ("xy"));

  // #2631: toSorted with a comparator in a variable doesn't modify its receiver.
  const f = (x, y) => (x > y ? 1 : -1);
  const c = ["b", "a"];
  console.log(c.toSorted(f), c);
  const g = (x, y) => y - x;
  const ns = [1, 3, 2];
  console.log(ns.toSorted(g), ns);

  console.log(never_uses("a"), never_uses(1));

  // #2178: `u ?? "dflt"` with `u: object | undefined` is the object or the string.
  const u = undefined;
  const o = { k: 1 };
  console.log(u ?? "dflt", o ?? "dflt");

  // #1934: a tuple's length.
  const t = ["a", 1];
  const t3 = ["a", 1, true];
  console.log(t.length, t3.length, t.length + t3.length);
}

main();
