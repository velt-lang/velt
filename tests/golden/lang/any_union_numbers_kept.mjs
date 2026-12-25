// Node twin of any_union_numbers_kept.velt.
class M {
  a = 0;
  b = 0;
  c = 0;
  d = 0;
}
const m = new M();
for (const x of [7, 2.5, 16777217, 5000000000, "s"]) {
  m.a = x;
  console.log(m.a);
}
m.b = 3;
console.log(m.b);
m.b = 5000000000;
console.log(m.b);
m.b = null;
console.log(m.b);
for (const x of [1, 2.5, NaN, 5000000000]) {
  m.c = x;
  console.log(m.c);
}
for (const x of [0.5, "t"]) {
  m.d = x;
  console.log(m.d);
}

const t = { n: 1, f: 1 };
t.n = 7;
t.f = 2.5;
console.log(t.n, t.f, t["n"], t["f"]);
t.n = "text";
t.f = 3;
console.log(t.n, t.f, t["n"], t["f"]);

const values = {};
values["k"] = -0.25;
const list = [];
list.push(1, 1.5, "x");
list[0] = 0.75;
console.log(values["k"], list.join(","));

const x = 2.5;
console.log(x);
const wide = (v) => v;
console.log(wide(200), wide(300), wide(-1), wide("w"));
const keys = new Set([7, 300]);
console.log(keys.has(300), keys.has(7), keys.has(2.5), keys.delete(300), keys.size);
class W {
  constructor(v) {
    this.v = v;
  }
}
const Wide = W;
console.log(new Wide(300).v, new Wide(5).v);
