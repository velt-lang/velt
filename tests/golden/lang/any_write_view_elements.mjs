// Node twin of any_write_view_elements.velt: prints its .out.

class S {
    held = {
        id: 0
    };
}
class Sub extends S {
    own = {
        id: 0
    };
}
function elements() {
    const g = {
        id: 1,
        x: 2
    };
    const typed = new Sub();
    const s = typed;
    s.own = g;
    typed.own.id = 5;
    console.log(g.id);
    const xs = [
        {
            id: 0
        }
    ];
    const a = xs;
    a[0] = g;
    a[1] = g;
    xs[0].id = 6;
    xs[1].id++;
    console.log(g.id, xs.length);
}
elements();
