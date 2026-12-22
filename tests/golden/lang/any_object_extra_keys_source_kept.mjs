// Node twin of any_object_extra_keys_source_kept.velt: its .out is this program's output.

function back(x) {
  return x;
}

function show(label, g) {
  console.log(label, g.a, g.name, g.b, "b" in g, "zz" in g);
}

const src = { a: 1, name: "first name, on the heap", b: "an extra value on the heap" };
const x = back(src);
src.b = "written to the source";
show("source written", x);

// More source types than are told apart, each with a key of its own.
const many = [
  { a: 1, k1: "one" },
  { a: 2, k2: "two" },
  { a: 3, k3: "three" },
  { a: 4, k4: "four" },
  { a: 5, k5: "five" },
  { a: 6, k6: "six" },
  { a: 7, k7: "seven" },
  { a: 8, k8: "eight" },
  { a: 9, k9: "nine" },
  { a: 10, k10: "ten" },
  { a: 11, name: "no other key" },
];
for (let i = 0; i < many.length; i++) {
  const o = back(many[i]);
  console.log(i, o.a, o.name, o["k" + (i + 1)], "k1" in o);
}

// Records.
const r = Object.create(null);
r.a = 1;
show("record of a", back(r));
r.name = "n";
show("record of a, name", back(r));
r.b = 2;
const r3 = back(r);
show("record with b", r3);
r.c = 3;
delete r.b;
const r4 = back(r);
show("record b deleted", r4);
console.log(r4.c, r3.b, r3.c);

// Keys added after the conversion, to a record that had none the type lacks.
const later = Object.create(null);
later.a = 1;
const lt = back(later);
later.b = 5;
show("added later", lt);

// Function keys only.
const f = back({
  a: 6,
  twice() {
    return this.a * 2;
  },
});
console.log("twice" in f, f.twice(), f.twice());
const g = Object.create(null);
g.a = 1;
g.call = (n) => n + 1;
console.log("call" in back(g), back(g).call(4));

// A list whose type holds itself, and an object its source refers to.
let list = null;
for (let i = 0; i < 4; i++) {
  list = { v: i, next: list, tag: "tag " + i };
}
const l = list;
const la = l;
console.log(la.tag, la.next.tag, la.next.next.next.tag, l.next?.v);
const o = { a: 1, b: null };
const c = o;
o.b = c;
const ca = c;
console.log(ca.b.a, ca.b.b.b.a);
o.b = null;
