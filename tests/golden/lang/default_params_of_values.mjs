class Fmt {
    pad = (s, n = 5, c = " ")=>c.repeat(Math.max(0, n - s.length)) + s;
    static up = (s, f = false)=>f ? s.toUpperCase() : s;
    hs = [];
    on = (h, once = false)=>{
        this.hs.push(h);
        return once ? 1 : this.hs.length;
    };
}
const f = new Fmt();
console.log(f.pad("ab") + "|" + f.pad("ab", 3) + "|" + f.pad("ab", 4, "-") + "|" + f.pad("a", undefined, "+"));
console.log(Fmt.up("x"), Fmt.up("x", true), f.on(()=>{}), f.on(()=>{}, true));
const mk = (base)=>{
    let calls = 0;
    const next = (step = 1, log = "n")=>{
        calls += step;
        return log + (base + calls);
    };
    const reset = (to = 0)=>{
        calls = to;
    };
    return {
        next,
        reset
    };
};
const c = mk(10);
console.log(c.next(), c.next(5), c.next(undefined, "z"));
c.reset();
console.log(c.next());
c.reset(100);
console.log(c.next(2, "q"));
const { next } = mk(1);
console.log(next());
{
    const add = (a, b = 10)=>a + b;
    const sub = (a, b)=>a - b;
    const fs = [
        sub,
        add
    ];
    console.log(fs[0](5, 2), fs[1](5, 2));
    const gs = [
        add,
        sub
    ];
    console.log(gs[0](1, 2), gs[1](1, 2));
    const c = fs.length > 1 ? add : sub;
    console.log(c(1, 2));
    const c2 = fs.length > 1 ? sub : add;
    console.log(c2(1, 2));
    const hs = [
        add,
        (a, b)=>a * b,
        sub
    ];
    console.log(hs.map((h)=>h(3, 4)));
    const ks = [
        add,
        add
    ];
    console.log(ks[1](1));
    const a1 = async (x = 1)=>x;
    const a2 = async (x)=>x * 2;
    const as = [
        a1,
        a2
    ];
    console.log(await as[0](4), await as[1](4));
    const os = [
        {
            f: add
        },
        {
            f: sub
        }
    ];
    console.log(os[0].f(1, 2), os[1].f(1, 2));
    const tup = [
        add,
        sub
    ];
    console.log(tup[0](1), tup[1](1, 1));
    let w = sub;
    w = add;
    console.log(w(1, 1));
    const mm = {
        add,
        sub
    };
    for (const [k, f] of Object.entries(mm)){
        console.log(k, f(9, 1));
    }
}{
    const run = (xs, o = {
        n: 2
    })=>xs.slice(0, o.n);
    const r2 = run;
    console.log(r2([
        1,
        2,
        3
    ]), r2([
        1,
        2,
        3
    ], {
        n: 1
    }));
    const as = async (n, d = 2)=>{
        await null;
        return n * d;
    };
    const as2 = as;
    console.log(await as2(4), await as2(4, 5), await Promise.all([
        1,
        2
    ].map((x)=>as2(x))));
    const mid = (a = 1, b)=>a * 10 + b;
    const mid2 = mid;
    console.log(mid2(undefined, 5), mid2(3, 4), mid(undefined, 2));
    const rec = (n, acc = 1)=>n < 2 ? acc : rec(n - 1, acc * n);
    const rr = rec;
    console.log(rr(5), rec(4), rr(3, 10));
    const u = (a, b = "d")=>(a ?? "-") + (b ?? "=");
    const u2 = u;
    console.log(u2(null, "x"), u2("q", null), u("w"));
    const arr = ([x, y] = [
        1,
        2
    ], { z = 3 } = {})=>x + y + z;
    const arr2 = arr;
    console.log(arr2(), arr2([
        5,
        5
    ]), arr2([
        1,
        1
    ], {
        z: 9
    }));
}{
    const inc = (a, by = 1)=>a + by;
    function twice(f, x) {
        return f(f(x));
    }
    console.log(twice(inc, 3));
    function pipe(f, g) {
        return (a)=>g(f(a));
    }
    console.log(pipe(inc, inc)(1), pipe(inc, (x)=>"s" + x)(2));
    function wrap(f) {
        return (...a)=>f(...a);
    }
    console.log(wrap(inc)(1, 5), wrap(inc)(1));
    const h = {
        f: inc
    };
    console.log(h.f(1));
    h.f = (a, by = 7)=>a * by;
    console.log(h.f(2));
    let v = inc;
    v = (a)=>-a;
    console.log(v(3));
    const o = {};
    o.f = inc;
    console.log(o.f?.(1), o.f(1, 3));
    const an = inc;
    console.log(an(1), an(1, 1));
}{
    const add = (a, b = 10)=>a + b;
    const sub = (a, b)=>a - b;
    const yes = [
        1
    ].length > 0;
    const cmds = [
        {
            name: "add",
            run: add
        },
        {
            name: "sub",
            run: sub
        },
        {
            name: "mul",
            run: (a, b)=>a * b
        }
    ];
    for (const { name, run } of cmds){
        console.log(name, run(6, 3));
    }
    console.log(cmds.map((c)=>c.run(1, 1)), cmds.find((c)=>c.name === "sub")?.run(9, 1));
    const rev = [
        {
            name: "sub",
            run: sub
        },
        {
            name: "add",
            run: add
        }
    ];
    console.log(rev[1].run(2, 2));
    const o = yes ? {
        f: add
    } : {
        f: sub
    };
    console.log(o.f(1, 2));
    const o2 = yes ? {
        f: sub
    } : {
        f: add
    };
    console.log(o2.f(1, 2));
    const nest = [
        [
            add
        ],
        [
            sub
        ]
    ];
    console.log(nest[0][0](1, 2), nest[1][0](1, 2));
    const same = [
        {
            f: add
        },
        {
            f: add
        }
    ];
    console.log(same[0].f(1), same[1].f(1));
    const opt = (x)=>"o" + x;
    const pick = yes ? opt : (x)=>"p" + x;
    console.log(pick(), pick(2));
    const hs = [
        {
            cb: opt
        },
        {
            cb: (x)=>"q" + x
        }
    ];
    console.log(hs[0].cb(), hs[1].cb());
    const reg = new Map([
        [
            "add",
            {
                run: add,
                n: 1
            }
        ],
        [
            "sub",
            {
                run: sub,
                n: 2
            }
        ]
    ]);
    console.log(reg.get("add").run(1, 2), reg.get("sub").run(1, 2));
    const tbl = {
        a: {
            run: add
        },
        s: {
            run: sub
        }
    };
    console.log(tbl.a.run(1), tbl.s.run(1, 2), Object.values(tbl).map((v)=>v.run(8, 2)));
}