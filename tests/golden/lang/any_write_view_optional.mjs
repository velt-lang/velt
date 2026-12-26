// Node twin of any_write_view_optional.velt: prints its .out.

class S {
    held = {
        id: 0
    };
}
const s = new S();
const set = s;
set.held = {
    id: 1,
    x: 2
};
const held = s.held;
held.tag = "a";
console.log(held.tag, held.id);
