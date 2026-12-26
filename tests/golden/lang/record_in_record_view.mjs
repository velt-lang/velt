// Node twin of record_in_record_view.velt: the same program with its types removed.
// A record inside a record seen through a cast is the object's own (#7091): a write into it reaches
// the object, as in Node, however deep, and whatever the cast is from.

function fromObject() {
  const o = { a: { b: 1 } };
  const r = o;
  r["a"]["b"] = 5;
  console.log(o.a.b, r["a"]["b"]);
  const inner = r["a"];
  inner["b"] = inner["b"] + 1;
  console.log(o.a.b, r["a"]["b"]);
  o.a.b = 9;
  console.log(inner["b"]);
}

function fromAny() {
  const c = { d: 2 };
  const o = { a: { b: 1 }, c };
  const r = o;
  r["a"]["b"] = 5;
  r["c"]["e"] = 7;
  console.log(JSON.stringify(o));
  delete r["c"]["d"];
  console.log(JSON.stringify(o), Object.keys(r["c"]).join());
}

function fromRecord() {
  const o = { a: { b: 1 }, z: { b: 2 } };
  const r = o;
  r["a"]["b"] = 5;
  for (const x of Object.values(r)) x["b"] = x["b"] + 10;
  for (const [k, x] of Object.entries(r)) x["b"] = x["b"] + k.length;
  console.log(o["a"].b, o["z"].b);
}

function deeper() {
  const o = { a: { b: { c: 1 } } };
  const r = o;
  r["a"]["b"]["c"] = 5;
  console.log(o.a.b.c);
}

function maybe() {
  const o = { a: { b: 1 }, n: null };
  const r = o;
  const a = r["a"];
  if (a !== null) a["b"] = 4;
  console.log(o.a.b, r["n"]);
  const u = o;
  const x = u["a"];
  if (typeof x === "object" && x !== null) x["b"] = 8;
  console.log(o.a.b);
}

fromObject();
fromAny();
fromRecord();
deeper();
maybe();
