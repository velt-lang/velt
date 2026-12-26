// Node twin of any_call_argument_views.velt: prints its .out.

function bump(p) {
    p.id++;
}
class Counter {
    hit(p) {
        p.id += 10;
    }
}
function called() {
    const g = {
        id: 1,
        x: 2
    };
    const f = bump;
    f(g);
    f(g);
    const c = new Counter();
    c.hit(g);
    const fns = [
        (p)=>{
            p.id++;
        },
        (p, n = 2)=>{
            p.id += n;
        }
    ];
    for (const h of fns)h(g);
    const o = {
        go (p) {
            p.id *= 2;
        }
    };
    o.go(g);
    console.log(g);
}
function kinds() {
    const g = {
        id: 1,
        x: 2
    };
    const opt = (p)=>{
        if (p) p.id += 1;
    };
    opt(g);
    opt();
    const rest = (...ps)=>{
        for (const p of ps)p.id += 10;
    };
    rest(g, g);
    const either = (u)=>{
        if (u.kind === "a") u.n++;
        else u.s += "!";
    };
    const a = {
        kind: "a",
        n: 1,
        more: true
    };
    const b = {
        kind: "b",
        s: "x",
        more: true
    };
    either(a);
    either(b);
    const within = (q)=>{
        q.inner.id = 99;
        q.tag = "t";
    };
    const q = {
        inner: {
            id: 1,
            y: 1
        },
        tag: "",
        z: 0
    };
    within(q);
    console.log(g, a, b, q);
    const same = (p, r)=>p === r;
    console.log(same(g, g), same(g, {
        id: 1,
        x: 2
    }));
}
function containers() {
    const g = {
        id: 1,
        x: 2
    };
    const entries = (ps)=>{
        for(const k in ps)ps[k].id++;
    };
    const m = {
        a: {
            id: 1,
            x: 1
        }
    };
    entries(m);
    const named = (ps, k)=>{
        ps.a.id += 10;
        ps["a"].id += 100;
        const p = ps[k];
        p.id += 1000;
    };
    named(m, "a");
    const pair = ([p, n])=>{
        p.id += n;
    };
    const t = [
        g,
        3
    ];
    pair(t);
    const each = (ps)=>{
        for (const p of ps)p.id *= 5;
    };
    const xs = [
        g,
        {
            id: 2,
            x: 0
        }
    ];
    each(xs);
    console.log(m, g, xs);
}
function kept() {
    const all = [];
    const keep = (p)=>{
        all.push(p);
    };
    const g = {
        id: 1,
        x: 2
    };
    keep(g);
    g.id = 7;
    console.log(all[0].id);
    all[0].id = 8;
    const later = (p)=>()=>{
            p.id++;
            return p.id;
        };
    const f = later(g);
    f();
    console.log(f(), g.id);
}
called();
kinds();
containers();
kept();
