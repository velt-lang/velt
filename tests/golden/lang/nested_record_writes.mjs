// Node twin of nested_record_writes.velt: the same program with its types removed.
// A write to a record inside a record, reached in one expression, is the inner record's, as in
// Node: `r["a"]["b"] = 5` was lost.

function plain() {
  const r = { a: { b: 1 }, c: {} };
  r["a"]["b"] = 5;
  r["c"]["z"] = 6;
  console.log(JSON.stringify(r));
  r.a.b = 7;
  r.c["y"] = 8;
  console.log(JSON.stringify(r));
  const inner = r["a"];
  r["a"]["b"] = 9;
  console.log(JSON.stringify(inner));
}

function updates() {
  const r = { a: { b: 1 } };
  r["a"]["b"] += 5;
  r["a"]["b"]++;
  r.a.b -= 2;
  console.log(JSON.stringify(r));
  delete r["a"]["b"];
  r["a"]["c"] = 1;
  delete r.a.c;
  console.log(JSON.stringify(r));
}

function set(r, k, v) {
  r[k]["x"] = v;
  r[k][k] = v + k;
}

function deep() {
  const r = { a: { b: { c: 1 } } };
  r["a"]["b"]["c"] = 5;
  r["a"]["n"] = { m: 2 };
  r["a"]["n"]["m"] = 3;
  console.log(JSON.stringify(r));
}

function values() {
  const r = { a: { b: 1 } };
  r["a"]["b"] = { x: [1] };
  r["a"]["b"].x.push(2);
  console.log(JSON.stringify(r));
  const o = { by: { k: { n: 1 } } };
  o.by["k"]["n"] = 4;
  console.log(JSON.stringify(o));
}

function logical() {
  const r = { a: { b: 1 } };
  r["a"]["n"] ??= 3;
  r["a"]["b"] ??= 9;
  r["a"]["b"] ||= 9;
  r["a"]["b"] &&= 4;
  r.a.m ??= 5;
  console.log(JSON.stringify(r));
}

class Held {
  m = { a: { b: 1 } };
  static all = { a: {} };
  put(k) {
    this.m["a"][k] = 5;
    this.m["a"]["b"] += 1;
  }
}

function fields() {
  const c = new Held();
  c.put("x");
  c.m["a"]["y"] = 6;
  Held.all["a"]["q"] = 1;
  delete c.m["a"]["x"];
  console.log(JSON.stringify(c.m), JSON.stringify(Held.all));
}

function fromMap() {
  const m = new Map ([["k", { a: { b: 1 } }]]);
  m.get("k") ["a"]["b"] = 5;
  m.get("k") ["a"]["n"] = 6;
  console.log(JSON.stringify(m.get("k")));
}

function kinds() {
  const closed = { a: { x: 1, y: 2 } };
  closed["a"]["x"] = 5;
  closed["a"].y = 6;
  const index = { a: { b: 1 } };
  index["a"]["b"] = 7;
  const nulls = { a: { b: 1 } };
  nulls["a"]["b"] = null;
  const numbers = { a: { 1: "x" } };
  numbers["a"][1] = "y";
  numbers["a"][2] = "z";
  console.log(JSON.stringify([closed, index, nulls, numbers]));
}

function asValues() {
  const r = { a: { b: 1 } };
  const v = (r["a"]["b"] = 5);
  console.log(v, JSON.stringify(r));
  [r["a"]["b"], r["a"]["c"]] = [7, 8];
  ({ q: r["a"]["d"] } = { q: 9 });
  console.log(JSON.stringify(r));
  for (r["a"]["b"] of [2, 3]) console.log(JSON.stringify(r));
}

function generic (r, k, v) {
  r[k][k] = v;
}

async function later() {
  const r = { a: {} };
  generic(r, "a", [1]);
  r["a"]["z"] = await Promise.resolve([3]);
  console.log(JSON.stringify(r));
}

let order = "";
function key(k) {
  order += k;
  return k;
}

plain();
updates();
const q = { a: { x: "old" } };
set(q, "a", "new");
console.log(JSON.stringify(q));
deep();
values();
logical();
fields();
fromMap();
kinds();
asValues();
await later();
const r = { a: {} };
r[key("a")][key("b")] = key("c").length;
console.log(order, JSON.stringify(r));
