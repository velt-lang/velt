// Node twin of overload_any_fields.velt: prints its .out.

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
        function f() {
            return {
                b: box(s)
            };
        }
        t = f().b.v;
        console.log(t.length);
    }
    {
        let t = null;
        function f1() {
            return {
                b: box(s)
            };
        }
        console.log([
            ...f1().b.xs.entries()
        ].length);
    }
    {
        let t = null;
        const f = ()=>({
                b: box(s),
                n: 1
            });
        const r = f();
        t = r.b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const o = {
            a: {
                b: box(s)
            }
        };
        t = o.a.b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const { b } = {
            b: box(s)
        };
        t = b.v;
        console.log(t.length);
    }
    {
        let t = null;
        function f2() {
            return {
                b: box(s)
            };
        }
        const { b } = f2();
        t = b.v;
        console.log(t.length);
    }
    {
        let t = null;
        t = [
            {
                b: box(s)
            }
        ][0].b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const m = [
            1,
            2
        ].map((n)=>({
                n,
                b: box(s)
            }));
        t = m[1].b.v;
        console.log(t.length, m[0].n);
    }
    {
        let t = null;
        const o = {
            b: box(s)
        };
        const q = o;
        t = q.b.v;
        console.log(t.length, q === o);
    }
    {
        let t = null;
        function h() {
            const o = {
                b: box(s)
            };
            return o;
        }
        t = h().b.v;
        console.log(t.length);
    }
    {
        let t = null;
        async function g() {
            return {
                b: box(s)
            };
        }
        await g().then((o)=>{
            t = o.b.v;
            console.log(t.length);
        });
    }
    {
        let t = null;
        function id(x) {
            return {
                x
            };
        }
        t = id(box(s)).x.v;
        console.log(t.length);
    }
    {
        let t = null;
        const f = (c)=>c ? {
                b: box(s)
            } : null;
        const r = f(true);
        if (r) {
            t = r.b.v;
            console.log(t.length);
        }
    }
    {
        let t = null;
        const o = {
            ...box(s)
        };
        t = o.v;
        console.log(t.length, o.xs.length);
    }
    {
        let t = null;
        const o = {
            a: 1,
            ...box(s),
            v: "zz"
        };
        t = o.v;
        console.log(t.length, o.a);
    }
    {
        let t = null;
        const b = box(s);
        const o = {
            b,
            c: 1
        };
        t = o.b.v;
        console.log(t.length, o);
    }
    {
        let t = null;
        const o = {
            ...box(s),
            k: box(s)
        };
        console.log(o.v, o.k.v);
    }
    {
        let t = null;
        function id1(x) {
            return [
                {
                    x
                }
            ];
        }
        t = id1(box(s))[0].x.v;
        console.log(t.length);
    }
    {
        let t = null;
        function u(x) {
            return x.v.length;
        }
        const b = box(s);
        console.log(u(b));
    }
    {
        let t = null;
        function u1(x) {
            return x.v.length;
        }
        console.log(u1(box(s)));
    }
}
async function instances() {
    {
        let t = null;
        function f() {
            return {
                b: make(s)
            };
        }
        t = f().b.v;
        console.log(t.length);
    }
    {
        let t = null;
        function f1() {
            return {
                b: make(s)
            };
        }
        console.log([
            ...f1().b.xs.entries()
        ].length);
    }
    {
        let t = null;
        const f = ()=>({
                b: make(s),
                n: 1
            });
        const r = f();
        t = r.b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const o = {
            a: {
                b: make(s)
            }
        };
        t = o.a.b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const { b } = {
            b: make(s)
        };
        t = b.v;
        console.log(t.length);
    }
    {
        let t = null;
        function f2() {
            return {
                b: make(s)
            };
        }
        const { b } = f2();
        t = b.v;
        console.log(t.length);
    }
    {
        let t = null;
        t = [
            {
                b: make(s)
            }
        ][0].b.v;
        console.log(t.length);
    }
    {
        let t = null;
        const m = [
            1,
            2
        ].map((n)=>({
                n,
                b: make(s)
            }));
        t = m[1].b.v;
        console.log(t.length, m[0].n);
    }
    {
        let t = null;
        const o = {
            b: make(s)
        };
        const q = o;
        t = q.b.v;
        console.log(t.length, q === o);
    }
    {
        let t = null;
        function h() {
            const o = {
                b: make(s)
            };
            return o;
        }
        t = h().b.v;
        console.log(t.length);
    }
    {
        let t = null;
        async function g() {
            return {
                b: make(s)
            };
        }
        await g().then((o)=>{
            t = o.b.v;
            console.log(t.length);
        });
    }
    {
        let t = null;
        function id(x) {
            return {
                x
            };
        }
        t = id(make(s)).x.v;
        console.log(t.length);
    }
    {
        let t = null;
        const f = (c)=>c ? {
                b: make(s)
            } : null;
        const r = f(true);
        if (r) {
            t = r.b.v;
            console.log(t.length);
        }
    }
    {
        let t = null;
        const o = {
            ...make(s)
        };
        t = o.v;
        console.log(t.length, o.xs.length);
    }
    {
        let t = null;
        const o = {
            a: 1,
            ...make(s),
            v: "zz"
        };
        t = o.v;
        console.log(t.length, o.a);
    }
    {
        let t = null;
        const b = make(s);
        const o = {
            b,
            c: 1
        };
        t = o.b.v;
        console.log(t.length, o);
    }
    {
        let t = null;
        const o = {
            ...make(s),
            k: make(s)
        };
        console.log(o.v, o.k.v);
    }
    {
        let t = null;
        function id1(x) {
            return [
                {
                    x
                }
            ];
        }
        t = id1(make(s))[0].x.v;
        console.log(t.length);
    }
}
await objects();
await instances();
