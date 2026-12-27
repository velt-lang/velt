// Node twin of class_spread_hidden.velt.
function fields() {
    class P {
        y = 1;
        s = "ps";
        constructor(y = 1){
            this.y = y;
        }
    }
    class Q extends P {
        last = "ql";
        n = 3;
    }
    const p = new Q(5);
    const a = {
        last: "mine",
        ...p
    };
    console.log(a, a.last);
    const b = {
        ...p,
        last: "after"
    };
    console.log(b, b.last);
    const c = {
        s: "own",
        k: 0,
        ...p,
        ...new P(9)
    };
    console.log(c, c.s);
    const d = {
        ...{
            ...p
        },
        z: 1
    };
    console.log(d, JSON.stringify(d), Object.keys(d));
    const e = {
        ...d
    };
    console.log(e, "last" in e, "s" in e, "nope" in e);
    console.log({
        w: {
            ...p
        }
    }, [
        {
            ...p
        }
    ], new Map([
        [
            "k",
            {
                ...p
            }
        ]
    ]));
}
fields();
function later() {
    class P {
        y = 1;
        s = 1;
        bump() {
            this.y++;
            this.s++;
            return this.s;
        }
    }
    class Q extends P {
        last = [
            1
        ];
        add() {
            this.last.push(this.last.length + 1);
            return 7;
        }
    }
    const q = new Q();
    const p = q;
    console.log({
        ...p,
        n: p.bump()
    });
    console.log({
        ...p,
        n: q.add(),
        m: p.bump()
    });
    let v = new P();
    console.log({
        ...v,
        n: (v = new Q(), 1),
        ...v
    });
    const xs = [
        new Q(),
        new P()
    ];
    let i = 0;
    console.log({
        ...xs[i++],
        j: i,
        ...xs[i]
    });
    function next() {
        return xs.pop();
    }
    console.log({
        ...next(),
        k: 1
    }, {
        ...next()
    }, xs.length);
    for(let r = 0; r < 3; r++){
        const c = {
            ...p,
            r
        };
        p.bump();
        if (r == 1) {
            continue;
        }
        console.log(c, JSON.stringify(c));
    }
}
later();
function inside() {
    class P {
        y = 1;
        s = "s";
        q = 2;
        rest() {
            const { s, ...r } = this;
            return r;
        }
        all() {
            return {
                ...this
            };
        }
        two() {
            const { y, ...r } = this;
            const { ...t } = r;
            return t;
        }
        none() {
            const { ...r } = this;
            return r;
        }
    }
    class Q extends P {
        last = true;
        o = 5;
        inner() {
            const { last, ...r } = this;
            return r;
        }
    }
    const p = new Q();
    console.log(p.rest(), p.all(), p.two(), p.none(), new Q().inner(), new P().rest());
    class Box {
        v;
        h;
        constructor(v){
            this.v = v;
            this.h = v;
        }
        copy() {
            return {
                ...this
            };
        }
    }
    function un(b) {
        return {
            ...b
        };
    }
    console.log({
        ...new Box(1)
    }, {
        ...new Box("a")
    }, new Box([
        1
    ]).copy(), un(new Box("z")), un(new Box({
        a: 1
    })));
    const { v, ...r } = new Box(3);
    console.log(v, r);
    function show(x) {
        console.log(x);
    }
    function pass(x) {
        show(x);
    }
    class Lone {
        z = 1;
    }
    pass({
        ...new Lone()
    });
    class W {
        a = 1;
        b = 2;
    }
    const id = (x)=>x;
    const w = id({
        ...new W()
    });
    const s = `${JSON.stringify(w)}`;
    console.log(s);
}
inside();
function made() {
    class W {
        a = 1;
        b = 2;
        m() {
            return this.b;
        }
    }
    class V extends W {
        c = "c";
        f = ()=>1;
    }
    const w = new V();
    const x = {
        ...w
    };
    console.log(x);
    const y = {
        ...w
    };
    console.log(y, y.c);
    function take(a) {
        return JSON.stringify(a);
    }
    console.log(take({
        ...w
    }));
    let z = {
        a: 5
    };
    z = {
        ...w
    };
    console.log(z);
    const t = z;
    console.log(t, Object.entries(t).length);
    const u = {
        ...t,
        d: 1
    };
    u.a = 9;
    console.log(u, z);
    const o = {
        ...w
    };
    console.log(o.b, o.c, Object.keys(o), o.f());
    o.b = 7;
    console.log(o, w.m());
    delete o.b;
    console.log(o);
    const k = structuredClone({
        ...new W()
    });
    console.log(k);
    const arr = [
        w,
        new W()
    ].map((e)=>({
            ...e,
            i: 1
        }));
    arr.push({
        a: 3,
        i: 4
    });
    console.log(arr);
    const same = {
        ...w
    };
    const other = same;
    other.a = 77;
    console.log(same, Object.values(same).length);
}
made();
function dynamic() {
    class P {
        y = 1;
        s = "s";
        get g() {
            return 3;
        }
        toJSON() {
            return "json";
        }
    }
    class Q extends P {
        last = [];
        extra = {
            d: 1
        };
        when = undefined;
        big = 5;
        fn() {
            return 1;
        }
    }
    const p = new Q();
    const c = {
        ...p
    };
    console.log(c, JSON.stringify({
        y: {
            ...new P()
        }
    }), c.y);
    const px = new Proxy(p, {});
    console.log({
        ...px
    });
    const pc = new Proxy({
        ...new P()
    }, {});
    console.log(pc.y, Object.keys(pc), "s" in pc);
    const an = p;
    console.log({
        ...an
    });
    const list = [
        {
            ...p
        },
        1
    ];
    console.log(list, list[0].extra.d);
    const m = new Map();
    m.set("k", {
        ...p
    });
    console.log(m, m.get("k").last);
    console.log(Object.assign({}, p, {
        y: 2
    }), Object.assign({
        a: 1
    }, new P()));
}
dynamic();
function optional() {
    class P {
        y = 2;
        s = 1;
    }
    class Q extends P {
        last = 7;
    }
    const p = new Q();
    const no = p.y === 3;
    console.log({
        ...p,
        ...no ? {
            last: 1
        } : {},
        k: 1
    });
    console.log({
        ...p,
        ...!no ? {
            last: 1
        } : {},
        k: 1
    });
    const part = {};
    console.log({
        ...p,
        ...part
    }, {
        ...part,
        ...p
    });
    part.last = 5;
    console.log({
        ...p,
        ...part
    }, {
        ...part,
        ...p
    });
    const s = {
        s: 9,
        y: 0
    };
    console.log({
        ...s,
        ...p
    }, {
        ...p,
        ...s
    });
}
optional();
async function others() {
    class E0 {
    }
    class E1 extends E0 {
        a = 1;
    }
    const e = new E1();
    console.log({
        ...e
    }, {
        ...e,
        k: 2
    }, {
        k: 1,
        ...e
    });
    class P {
        y = 1;
        s = "s";
    }
    async function f(p) {
        await null;
        return {
            ...p
        };
    }
    f(new P()).then((r)=>console.log(r));
    const g = async ()=>{
        const c = {
            ...new P()
        };
        await null;
        return c;
    };
    console.log(await g());
    function* gen(p) {
        yield {
            ...p
        };
    }
    for (const v of gen(new P())){
        console.log(v);
    }
    let big = 0;
    for(let i = 0; i < 1000; i++){
        const c = {
            ...new P()
        };
        big += Object.keys(c).length;
    }
    console.log(big);
    const cond = (b, p)=>({
            x: 1,
            ...b ? {
                ...p
            } : {
                y: 0
            }
        });
    console.log(cond(true, new P()), cond(false, new P()));
    try {
        throw {
            ...new P()
        };
    } catch (err) {
        console.log(err);
    }
}
await others();
