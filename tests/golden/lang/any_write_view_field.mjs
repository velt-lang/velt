// Node twin of any_write_view_field.velt: prints its .out.

class S {
    held = {
        id: 0
    };
    set v(p) {
        p.id = 40;
    }
}
function put(o, v) {
    o.held = v;
}
const g = {
    id: 1,
    x: 2
};
const s = new S();
s.v = g;
console.log(g.id);
s.held = g;
g.id = 41;
console.log(s.held.id);
const typed = new S();
put(typed, g);
typed.held.id = 42;
console.log(g);
