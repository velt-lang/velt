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

const G = { b: "g", a: 0 };

let M = { b: "m", a: 8 };

let calls = 0;

function at(i) {
  calls++;
  return i;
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
  const arr = [p2, p1, p3];
  const ws = [{ k: p2 }];
  const i = 2;
  show("element", { ...arr[0], c: true });
  show("element at a variable", { ...arr[i] });
  show("two elements", { ...arr[0], ...arr[2] });
  show("field of an element", { ...ws[0].k });
  show("element at an expression", { ...arr[i - 2] });
  show("element at a call", { ...arr[at(0)], ...arr[at(1)] });
  console.log("index calls", calls);
  show("constant", { ...G, ...p1 });
  show("module let", { ...M, ...p1 });
  M = { a: 7, b: "n" };
  show("module let again", { ...M, c: true });
  const e = { ...arr[0] };
  e.c = false;
  show("element then a write", e);
  for (const k in { ...arr[2] }) {
    console.log("element in", k);
  }
  const q = { y: 1, x: 2 };
  const q2 = { ...q };
  console.log("q", q, q2, Object.keys(q2).join(","), JSON.stringify(q2));
}
main();
