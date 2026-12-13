// The Node twin of tests/golden/lang/record_cast_object_view.velt (the same program without
// its types).
class Point {
  x = 1;
  y = 2;
}

function bump(r, k) {
  r[k] = r[k] + 10;
}

function main() {
  const g = { a: 1, b: 2 };
  const r = g;
  r.a = 5;
  console.log(g.a, r.a);
  g.b = 7;
  console.log(r.b, Object.keys(r).join(","), Object.values(r).join(","), "a" in r, "z" in r);
  bump(r, "b");
  console.log(g.b, JSON.stringify(r));
  for (const [k, v] of Object.entries(r)) console.log(k, v);

  // Through `any`, of a class instance, and of string values.
  const p = new Point();
  const q = p;
  q["x"] = 3;
  console.log(p.x, q.y);
  const names = { first: "Ada", last: "L" };
  const n = names;
  n.last = "Lovelace";
  console.log(names.last, Object.values(n).join(" "));

  // Two conversions of one object are one record.
  const r2 = g;
  console.log(r2 === r, r2.a);

  // An `any` holding the object: the record and the `any` name one object too.
  const held = g;
  const viaAny = held;
  viaAny.a = 9;
  console.log(held.a, g.a);
}

main();
