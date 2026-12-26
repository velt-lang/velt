// Node twin of record_value_write_view.velt: prints its .out.

const g = {
    id: 1,
    x: 2
};
const all = {
    a: g
};
const r = all;
r.a.id = 5;
console.log(g.id);
r["a"].id++;
console.log(g.id);
const p = r.a;
p.id = 9;
console.log(g, all.a === g);
