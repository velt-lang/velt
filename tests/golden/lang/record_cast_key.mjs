// The Node twin of tests/golden/lang/record_cast_key.velt; its .out is what Node 22 prints.
// As `record_cast_identity`, as a key.
const made = new Proxy({}, {});
const o = { a: "x" };
const r = o;
const m = new Map();
m.set(o, 1);
console.log(m.get(r));
