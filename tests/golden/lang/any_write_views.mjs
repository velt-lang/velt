// Node twin of any_write_views.velt: prints its .out.

class S {
    held = {
        id: 0
    };
    maybe = null;
    opt;
    rows = [];
    either = {
        kind: "a",
        n: 0
    };
    last = {
        id: 0
    };
    set v(p) {
        p.id = 40;
        this.last = p;
    }
}
function fields() {
    const g = {
        id: 1,
        x: 2
    };
    const typed = new S();
    const s = typed;
    s.v = g;
    console.log(g.id);
    s.held = g;
    g.id = 41;
    console.log(s.held.id, typed.held.id, typed.last.id);
    typed.held.id = 42;
    console.log(g, s.held === g);
    s.maybe = g;
    s.opt = g;
    if (typed.maybe) typed.maybe.id++;
    if (typed.opt) typed.opt.id++;
    console.log(g.id);
    s.maybe = null;
    s.opt = undefined;
    console.log(typed.maybe, typed.opt);
}
function containers() {
    const g = {
        id: 1,
        x: 2
    };
    const typed = new S();
    const s = typed;
    s.rows = [
        g,
        {
            id: 3,
            y: 1
        }
    ];
    typed.rows[0].id = 7;
    console.log(g.id, typed.rows.length);
    const r = {};
    const d = r;
    d.a = g;
    r.a.id = 8;
    console.log(g.id);
    g.id = 9;
    console.log(r.a.id);
}
function unions() {
    const typed = new S();
    const s = typed;
    const a = {
        kind: "a",
        n: 1,
        more: true
    };
    s.either = a;
    if (typed.either.kind === "a") typed.either.n = 2;
    console.log(a.n);
    const b = {
        kind: "b",
        s: "x",
        more: true
    };
    s.either = b;
    if (typed.either.kind === "b") typed.either.s += "!";
    console.log(b.s);
}
function others() {
    const g = {
        id: 1,
        x: 2
    };
    const typed = new S();
    Reflect.set(typed, "held", g);
    typed.held.id = 10;
    console.log(g.id);
}
fields();
containers();
unions();
others();
