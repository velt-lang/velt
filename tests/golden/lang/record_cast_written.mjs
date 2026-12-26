// The Node twin of tests/golden/lang/record_cast_written.velt; its .out is what Node 22 prints.
// A write through the record an object is cast to reaches the object (#6427).
const made = new Proxy({}, {});
const base = { href: "h" };
const r = base;
r["target"] = "t";
console.log(base.target);
