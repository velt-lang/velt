// Node twin of any_later_cast_field_by_cast.velt: prints its .out.

const o = { a: 1 };
(o).b = 5;
const c = o;
c.b++;
console.log(o.b, c.b);
o.b = 9;
console.log(c.b, (o).b);

const u = { a: 1 };
(u).b = 5;
const both = u;
both.b++;
both.a++;
console.log((u).b, both.b, JSON.stringify(u));

const n = { a: 1 };
(n).b = 5;
const m = n;
if (m) {
  m.b++;
  console.log(n.b, m.b);
}

const two = { a: 1 };
(two).b = 1;
(two).c = 2;
const third = two;
third.c++;
const every = two;
every.c++;
every.b++;
console.log(JSON.stringify(two), third.c, every.c);

const r = { a: 1 };
(r).b = 5;
const read = r;
(r).b = 8;
console.log(read.b);
