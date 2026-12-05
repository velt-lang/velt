// Node twin of key_order_spread.velt.
function show(label, o) {
  console.log(label, o, Object.keys(o).join(","), JSON.stringify(o));
}

function main() {
  const p1 = { a: 1, b: "x" };
  const p2 = { b: "y", a: 2 };
  show("p1", p1);
  show("p2", p2);
  show("copy", { ...p2 });
  show("then a key", { ...p2, c: true });
  show("key first", { c: false, ...p1 });
  show("key again", { ...p2, a: 5 });
  show("two sources", { ...p1, ...p2 });
  show("reversed", { ...p2, ...p1 });
  const anon = { ...p2, z: 1 };
  console.log("anon", anon, Object.keys(anon).join(","), JSON.stringify(anon));
  for (const k in { ...p2, c: true }) {
    console.log("in", k);
  }
  const q = { y: 1, x: 2 };
  const q2 = { ...q };
  console.log("q", q, q2, Object.keys(q2).join(","), JSON.stringify(q2));
}
main();
