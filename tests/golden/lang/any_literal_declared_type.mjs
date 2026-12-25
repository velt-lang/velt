function bump(p) {
    p.id++;
}
function build(id) {
    const o = {};
    o.id = id;
    if (id > 1) {
        o.name = "big";
    }
    return o;
}
function added() {
    const out = {};
    out.id = 1;
    out.name = "n";
    const p = out;
    p.id = 5;
    console.log(out.id, p, p === out);
    console.log(build(1), build(2).name);
    const b = build(3);
    b.name = "c";
    console.log(b);
    const g = out;
    g.id = 9;
    bump(out);
    console.log(out.id, g.name, p.id);
    const list = [out];
    list[0].id = 0;
    console.log(out.id);
    const rows = [{ id: 1 }, { id: 2 }];
    rows[0].seen = true;
    rows[1].id = 7;
    console.log(rows);
}
class Box {
    p = { id: 0 };
}
function passed() {
    const m = { id: 1 };
    m.x = 2;
    bump(m);
    console.log(m.id);
    const f = m;
    f.id = 7;
    console.log(m.id);
    function ret() {
        return m;
    }
    ret().id = 9;
    console.log(m.id);
    const s = new Box();
    s.p = m;
    s.p.id = 5;
    console.log(m.id, s.p === m);
}
added();
passed();
export {};
