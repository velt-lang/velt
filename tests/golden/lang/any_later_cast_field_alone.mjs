// Node twin of any_later_cast_field_alone.velt: prints its .out.

const d = { a: 1 };
d.b = 5;
const e = d;
e.b++;
console.log(d.b, e.b);
