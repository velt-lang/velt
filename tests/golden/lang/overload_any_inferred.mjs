// Node twin of overload_any_inferred.velt: prints its .out.

function box(t) {
    return typeof t === "string" ? {
        v: t,
        xs: [
            t,
            "b"
        ]
    } : {
        v: t,
        xs: [
            t
        ]
    };
}
class P {
    v;
    xs;
    constructor(v, xs){
        this.v = v;
        this.xs = xs;
    }
}
class Q {
    v;
    xs;
    constructor(v, xs){
        this.v = v;
        this.xs = xs;
    }
}
function make(t) {
    return typeof t === "string" ? new P(t, [
        t,
        "b"
    ]) : new Q(t, [
        t
    ]);
}
const s = "str";
async function objects() {
    {
        let t = null;
        const b = box(s);
        t = b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const g = ()=>box(s);
        t = g().v;
        console.log(t.length);
    }
    {
        let t = null;
        function g() {
            return box(s);
        }
        console.log([
            ...g().xs.entries()
        ].length);
        t = g().v;
        console.log(t.length);
    }
    {
        let t = null;
        const r = [
            box(s)
        ];
        t = r[0].v;
        console.log(t.length);
    }
    {
        let t = null;
        const o = {
            b: box(s)
        };
        console.log([
            ...o.b.xs.entries()
        ].length);
        t = o.b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const { v } = box(s);
        t = v;
        console.log(t.length);
    }
    {
        let t = null;
        const { xs } = box(s);
        console.log([
            ...xs.entries()
        ].length);
    }
    {
        let t = null;
        const xs = [
            1,
            2
        ].map(()=>box(s));
        t = xs[0].v;
        console.log(t.length);
    }
    {
        let t = null;
        const b = s ? box(s) : box("q");
        t = b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const b = box(s);
        const o = {
            b
        };
        t = o.b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const r = [
            box(s),
            box("q")
        ];
        for (const x of r){
            t = x.v;
            console.log(t.length);
        }
    }
    {
        let t = null;
        const m = new Map([
            [
                "a",
                box(s)
            ]
        ]);
        t = m.get("a").v;
        console.log(t.length);
    }
    {
        let t = null;
        let b = box(s);
        t = b.v;
        console.log(t.length);
        b = box("z");
        console.log(b.v);
    }
    {
        let t = null;
        function f(x) {
            return x.v.length;
        }
        console.log(f(box(s)));
    }
    {
        let t = null;
        const [a, c] = [
            box(s),
            box("k")
        ];
        t = a.v;
        console.log(t.length, c.v);
    }
    {
        let t = null;
        const b = box(s) ?? box("q");
        t = b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const { v: q, xs: [z] } = box(s);
        t = q;
        console.log(t.length);
        t = z;
        console.log(t.length);
    }
    {
        let t = null;
        async function h() {
            return box(s);
        }
        t = (await h()).v;
        console.log(t.length);
    }
}
async function instances() {
    {
        let t = null;
        const b = make(s);
        t = b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const g = ()=>make(s);
        t = g().v;
        console.log(t.length);
    }
    {
        let t = null;
        function g() {
            return make(s);
        }
        console.log([
            ...g().xs.entries()
        ].length);
        t = g().v;
        console.log(t.length);
    }
    {
        let t = null;
        const r = [
            make(s)
        ];
        t = r[0].v;
        console.log(t.length);
    }
    {
        let t = null;
        const o = {
            b: make(s)
        };
        console.log([
            ...o.b.xs.entries()
        ].length);
        t = o.b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const { v } = make(s);
        t = v;
        console.log(t.length);
    }
    {
        let t = null;
        const { xs } = make(s);
        console.log([
            ...xs.entries()
        ].length);
    }
    {
        let t = null;
        const xs = [
            1,
            2
        ].map(()=>make(s));
        t = xs[0].v;
        console.log(t.length);
    }
    {
        let t = null;
        const b = s ? make(s) : make("q");
        t = b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const b = make(s);
        const o = {
            b
        };
        t = o.b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const r = [
            make(s),
            make("q")
        ];
        for (const x of r){
            t = x.v;
            console.log(t.length);
        }
    }
    {
        let t = null;
        const m = new Map([
            [
                "a",
                make(s)
            ]
        ]);
        t = m.get("a").v;
        console.log(t.length);
    }
    {
        let t = null;
        let b = make(s);
        t = b.v;
        console.log(t.length);
        b = make("z");
        console.log(b.v);
    }
    {
        let t = null;
        const [a, c] = [
            make(s),
            make("k")
        ];
        t = a.v;
        console.log(t.length, c.v);
    }
    {
        let t = null;
        const b = make(s) ?? make("q");
        t = b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const { v: q, xs: [z] } = make(s);
        t = q;
        console.log(t.length);
        t = z;
        console.log(t.length);
    }
    {
        let t = null;
        async function h() {
            return make(s);
        }
        t = (await h()).v;
        console.log(t.length);
    }
}
await objects();
await instances();
function length(x) {
    return x.v.length;
}
console.log(length(box(s)));
