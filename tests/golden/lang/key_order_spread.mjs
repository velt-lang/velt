// Node twin of key_order_spread.velt.
function show(label, o) {
  console.log(label, o, Object.keys(o).join(","), JSON.stringify(o));
}

function made(n) {
  return { b: "m", a: n };
}

function copy(t) {
  return { ...t };
}

function mark(p) {
  p.c = true;
  return 9;
}

function keys(o) {
  return Object.keys(o).join(",") + " " + JSON.stringify(o);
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
  const p3 = { c: true, a: 0, b: "z" };
  show("optional first", { ...p3, ...p1 });
  show("optional last", { ...p1, ...p3 });
  show("from a call", { ...made(7), c: false });
  const h = { p: p2, q: p1 };
  show("from a field", { ...h.p });
  show("two fields", { ...h.p, ...h.q });
  show("generic", copy(p2));
  const r1 = { b: 1 };
  const r2 = { a: 1, b: 2 };
  console.log("absent first", keys({ ...r1, ...r2 }));
  console.log("present first", keys({ ...r2, ...r1 }));
  console.log("absent then key", keys({ ...r1, a: 3 }));
  const p4 = { b: "v", a: 4 };
  show("call after", { ...p4, a: mark(p4) });
  const p5 = { b: "w", a: 5 };
  show("call before", { a: mark(p5), ...p5 });
  const f = () => ({ ...p1, ...p2 });
  show("in a closure", f());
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
