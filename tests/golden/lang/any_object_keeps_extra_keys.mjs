// Node twin of any_object_keeps_extra_keys.velt: its .out is this program's output.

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
  const seen = [];
  for (const k in g) seen.push(k);
  console.log(label, g.a, g.b, "b" in g, Object.keys(g), seen, JSON.stringify(g));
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
const spread = { ...typed };
show("spread", spread);
console.log(typed);

show("generic", keep(lit));

const nested = { inner: { a: 1, b: 2 }, n: 3, extra: true };
const o = passOuter(nested);
show("nested", o.inner);
console.log(o.extra, Object.keys(o), JSON.stringify(o));
