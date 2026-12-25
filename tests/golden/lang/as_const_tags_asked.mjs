// Node twin of tests/golden/lang/as_const_tags_asked.velt.
const part0 = ()=>{
    const v = {
        t: "a"
    };
    const w = v;
    console.log(w.t);
};
part0();
const part1 = ()=>{
    const v = {
        s: {
            t: "c",
            r: 3
        },
        n: 1
    };
    const w = v;
    console.log(w.s.t, w.n);
};
part1();
const part2 = ()=>{
    const v = {
        t: "a",
        n: 1
    };
    const w = v;
    console.log(w.t);
    const g = (u)=>u.t;
    console.log(g(v));
};
part2();
const part3 = ()=>{
    const mk = (n)=>({
            shape: {
                t: "s",
                w: n
            },
            id: n
        });
    const show = (o)=>(o.shape.t === "s" ? o.shape.w : o.shape.r) + o.id;
    console.log(show(mk(4)));
};
part3();
const part4 = ()=>{
    function mk(n) {
        if (n > 0) {
            return {
                k: "up",
                n
            };
        }
        return {
            k: "down",
            n,
            why: "neg"
        };
    }
    const wide = (s)=>s.k + s.n;
    const w = {
        k: "up",
        n: 4
    };
    console.log(wide(w));
    const x = mk(-3);
    if (x.k === "down") {
        console.log(x.why.length);
    }
};
part4();
const part5 = ()=>{
    class Store {
        items = [];
        add(s) {
            if (s === "") {
                return {
                    added: false,
                    reason: "empty"
                };
            }
            this.items.push(s);
            return {
                added: true,
                size: this.items.length
            };
        }
    }
    const st = new Store();
    for (const s of [
        "a",
        "",
        "b"
    ]){
        const r = st.add(s);
        console.log(r.added ? r.size : r.reason);
    }
};
part5();
const part6 = ()=>{
    const parse = (t)=>{
        if (t === "") {
            return {
                tag: "none"
            };
        }
        const n = Number(t);
        return Number.isNaN(n) ? {
            tag: "err",
            msg: t + "?"
        } : {
            tag: "num",
            n
        };
    };
    const all = [
        "",
        "4",
        "z"
    ].map(parse);
    for (const p of all){
        if (p.tag === "none") {
            console.log("-");
            continue;
        }
        if (p.tag === "err") {
            console.log(p.msg.length);
            continue;
        }
        console.log(p.n * 2);
    }
};
part6();
const part7 = ()=>{
    function wrap(v) {
        return {
            some: true,
            v
        };
    }
    const none = {
        some: false
    };
    const pick = (b)=>b ? wrap(3) : none;
    const o = pick(true);
    console.log(o.some ? o.v + 1 : 0);
    const q = pick(false);
    console.log(q.some ? q.v : "none");
};
part7();
const part8 = ()=>{
    function r(n) {
        if (n === 1) {
            return {
                s: 1,
                a: "x"
            };
        }
        if (n === 2) {
            return {
                s: 2,
                b: [
                    1,
                    2
                ]
            };
        }
        return {
            s: 3,
            c: {
                d: n
            }
        };
    }
    let t = "";
    for(let i = 1; i < 5; i++){
        const v = r(i);
        if (v.s === 1) {
            t += v.a;
        } else if (v.s === 2) {
            t += v.b.length;
        } else {
            t += v.c.d;
        }
    }
    console.log(t);
};
part8();
const part9 = ()=>{
    const conf = {
        mode: "dark",
        size: 2
    };
    const use = (c)=>c.mode + c.size;
    console.log(use(conf));
    const s = conf.mode;
    console.log(s.toUpperCase(), conf);
};
part9();
const part10 = ()=>{
    const state = {
        cur: {
            st: "idle",
            n: 0
        },
        log: [
            "a"
        ]
    };
    const st = state;
    console.log(st.cur.st === "idle" ? st.cur.n : st.cur.job, st.log.length);
    console.log(JSON.stringify(st));
};
part10();
const part11 = ()=>{
    function a(k) {
        if (k > 0) {
            return {
                kind: "A",
                x: k
            };
        }
        return {
            kind: "B",
            y: String(k)
        };
    }
    function b(k) {
        const r = a(k);
        if (r.kind === "A") {
            return {
                kind: "C",
                z: r.x
            };
        }
        return r;
    }
    const u = b(3);
    console.log(u.kind);
    const w = b(-3);
    if (w.kind === "B") {
        console.log(w.y.length);
    } else {
        console.log(w.z);
    }
};
part11();
const part12 = ()=>{
    const shapes = [
        {
            kind: "sq",
            s: 2
        },
        {
            kind: "ci",
            r: 1
        },
        {
            kind: "sq",
            s: 3
        }
    ];
    const area = (x)=>{
        switch(x.kind){
            case "sq":
                return x.s * x.s;
            case "ci":
                return x.r * 3;
        }
    };
    console.log(shapes.map(area));
    const sq = shapes.filter((x)=>x.kind === "sq");
    console.log(sq.length);
};
part12();
const part13 = ()=>{
    const mk = (d)=>{
        const base = {
            d
        };
        if (d > 1) {
            return {
                ...base,
                lvl: "hi",
                extra: d * 2
            };
        }
        return {
            ...base,
            lvl: "lo"
        };
    };
    const m = mk(4);
    if (m.lvl === "hi") {
        console.log(m.extra + m.d);
    }
    console.log(mk(0));
};
part13();
