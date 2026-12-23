// Node twin of any_object_extra_keys_sources.velt: its .out is this program's output.

class C {
  a = 1;
  b = "cb";
}

function back(x) {
  return x;
}

function show(label, g) {
  console.log(label, g.a, g.b, "b" in g, "zz" in g, g.zz);
}

show("class", back(new C()));

const w = {
  items: [{ a: 1, b: 2 }, { a: 3, b: 4 }],
  one: { a: 5, b: 6 },
  u: { a: 7, b: 8 },
};
const tw = w;
for (const it of tw.items) {
  show("item", it);
}
show("option", tw.one);
show("union", tw.u);

const src = { a: 1, b: 2 };
const t = back(src);
src.b = 50;
console.log("source written", t.b);
show("twice", back(back(src)));

const n = back({ a: 1, b: undefined });
console.log("undefined", n.b, "b" in n);
const m = back({ a: 1, b: null });
console.log("null", m.b, "b" in m);
