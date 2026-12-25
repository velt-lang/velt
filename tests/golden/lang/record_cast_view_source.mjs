// The Node twin of tests/golden/lang/record_cast_view_source.velt; its .out is what Node 22 prints.
// A record cast of a view: the record, the view and the object they are made of are one, so a
// write to the object shows in all of them (#6427).
const made = new Proxy({}, {});
const w = { a: "x", hello() { return "h"; } };
const v = w;
const r = v;
w.a = "changed";
console.log(r["a"]);
