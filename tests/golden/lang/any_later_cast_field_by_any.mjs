// Node twin of any_later_cast_field_by_any.velt: prints its .out.

const o = { a: 1 };
o.b = 5;
const c = o;
c.b++;
console.log(o.b, c.b);
o.b = 9;
console.log(c.b);

function add(x , v) {
  x.b = v;
}
function inc(r) {
  r.b++;
  r.a++;
}
const p = { a: 1 };
add(p, 2);
inc(p);
inc(p);
console.log(p.a, p.b);

class Point {
  x = 1;
  bump() {
    this.x++;
  }
}
const point = new Point();
const held = point;
held.b = 3;
const seen = held;
seen.b++;
seen.x = 9;
point.bump();
console.log(held.b, seen.b, point.x, seen.x);

const s = { a: 1 };
s.name = "x";
const named = s;
named.name += "y";
const copy = { ...named };
copy.name = "z";
console.log(s.name, named.name, copy.name, JSON.stringify(s));
const k = { a: 1 };
const key = ["b"].join("");
k[key] = 4;
const keyed = k;
keyed.b++;
console.log(k.b, keyed.b);

async function later(x) {
  const r = x;
  await null;
  r.b++;
}
const t = { a: 1 };
t.b = 5;
await Promise.all([later(t), later(t)]);
console.log(t.b);
