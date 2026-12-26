// Node twin of any_field_write_view.velt: prints its .out.

class Holder {
    held = {
        id: 0
    };
    maybe;
    all = [];
    by = {};
    map = new Map();
    set v(p) {
        p.id = 40;
    }
}
const g = {
    id: 1,
    x: 2
};
const h = new Holder();
const s = h;
s.v = g;
console.log(g.id);
s.held = g;
g.id = 41;
console.log(s.held.id, h.held.id);
h.held.id++;
console.log(g.id);
s.maybe = g;
if (h.maybe) h.maybe.id++;
console.log(g.id);
s.all.push(g);
h.all[0].id++;
console.log(g.id);
s.by.k = g;
h.by["k"].id++;
console.log(g.id);
s.map.set("k", g);
const e = h.map.get("k");
if (e) e.id++;
console.log(g);
