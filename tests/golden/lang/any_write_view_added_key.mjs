// Node twin of any_write_view_added_key.velt: prints its .out.

class S {
    held = {
        id: 0
    };
}
function put(o, v) {
    o.held = v;
}
const g = {
    id: 1,
    x: 2
};
const s = new S();
put(s, g);
const held = s.held;
put(held, 3);
console.log(held.id, held.held);
