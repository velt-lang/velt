// Node twin of any_object_extra_keys_read.velt: its .out is this program's output.

function pass(x) {
  return x;
}

function passOuter(x) {
  return x;
}

function keep(v) {
  return v;
}

function show(label, g) {
  console.log(label, g.a, g.b, "b" in g, "c" in g, g.c);
}

const lit = { a: 1, b: 2 };
show("literal", pass(lit));

const created = Object.create(null);
created.a = 1;
created.b = 2;
show("created", pass(created));

const rec = {};
rec["a"] = 1;
rec["b"] = 2;
show("record", pass(rec));

const typed = lit;
const back = typed;
show("back", back);

show("generic", keep(lit));

const nested = { inner: { a: 1, b: 2 }, n: 3, extra: true };
const o = passOuter(nested);
show("nested", o.inner);
console.log("outer", o.n, o.extra, "extra" in o);

const w = pass({ a: 1, b: 2, f: (x) => x * 10 });
w.b = 20;
w.c = 30;
show("written", w);
console.log("called", w.f(4));
console.log("deleted", delete w.b, "b" in w, w.b, w.c);
w.b = 5;
console.log("again", w.b, "b" in w);

const plain = { a: 7 };
const pa = plain;
console.log("plain", pa.a, "b" in pa, pa.b);
