// The Node twin of tests/golden/lang/record_cast_source_written.velt; its .out is what Node 22 prints.
// A later write to the object shows in the record it was cast to (#6427).
const made = new Proxy({}, {});
const base = { href: "h" };
const r = base;
base.href = "z";
console.log(r["href"]);
