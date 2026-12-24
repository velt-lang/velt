// Node twin of tests/golden/lang/as_const_tags.velt.
const part0 = ()=>{
    function r(k) {
        if (k) {
            return {
                ok: "y",
                v: 1
            };
        }
        return {
            ok: "n",
            e: "no"
        };
    }
    const x = r(true);
    console.log(x.ok === "y" ? x.v : x.e);
};
part0();
const part1 = ()=>{
    function pick(on) {
        const s = on ? {
            t: "c",
            r: 2
        } : {
            t: "s",
            w: 3
        };
        return s.t === "c" ? s.r : s.w;
    }
    console.log(pick(true), pick(false));
};
part1();
const part2 = ()=>{
    const xs = [
        {
            t: "c",
            r: 2
        },
        {
            t: "s",
            w: 3
        }
    ];
    for (const s of xs){
        console.log(s.t === "c" ? s.r : s.w);
    }
};
part2();
const part3 = ()=>{
    function parse(s) {
        const n = Number(s);
        if (Number.isNaN(n)) {
            return {
                success: false,
                error: "bad " + s
            };
        }
        return {
            success: true,
            value: n
        };
    }
    for (const s of [
        "1",
        "x"
    ]){
        const p = parse(s);
        if (p.success) {
            console.log(p.value + 1);
        } else {
            console.log(p.error.length);
        }
    }
};
part3();
const part4 = ()=>{
    function parse(s) {
        const n = Number(s);
        if (Number.isNaN(n)) {
            return {
                success: false,
                error: "bad " + s
            };
        }
        return {
            success: true,
            value: n
        };
    }
    for (const s of [
        "1",
        "x"
    ]){
        const p = parse(s);
        if (!p.success) {
            console.log(p.error.length);
            continue;
        }
        console.log(p.value + 1);
    }
};
part4();
const part5 = ()=>{
    function f(n) {
        if (n === 0) {
            return {
                kind: "zero"
            };
        }
        if (n < 0) {
            return {
                kind: "neg",
                abs: -n
            };
        }
        return {
            kind: "pos",
            half: n / 2
        };
    }
    for (const n of [
        0,
        -4,
        6
    ]){
        const v = f(n);
        switch(v.kind){
            case "zero":
                console.log("z");
                break;
            case "neg":
                console.log(v.abs);
                break;
            case "pos":
                console.log(v.half);
                break;
        }
    }
};
part5();
const part6 = ()=>{
    function f(n) {
        if (n === 0) {
            return {
                kind: "zero"
            };
        }
        if (n < 0) {
            return {
                kind: "neg",
                abs: -n
            };
        }
        return {
            kind: "pos",
            half: n / 2
        };
    }
    const show = (v)=>{
        switch(v.kind){
            case "zero":
                return "z";
            case "neg":
                return "n" + v.abs;
            case "pos":
                return "p" + v.half;
        }
    };
    console.log([
        0,
        -4,
        6
    ].map(f).map(show).join());
};
part6();
const part7 = ()=>{
    class Api {
        get(id) {
            if (id < 0) {
                return {
                    ok: false,
                    code: 404
                };
            }
            return {
                ok: true,
                body: "b" + id
            };
        }
    }
    const api = new Api();
    const a = api.get(3);
    if (a.ok) {
        console.log(a.body);
    }
    const b = api.get(-1);
    if (!b.ok) {
        console.log(b.code);
    }
};
part7();
const part8 = ()=>{
    const tryIt = (f)=>{
        try {
            return {
                ok: true,
                value: f()
            };
        } catch (e) {
            return {
                ok: false,
                error: String(e)
            };
        }
    };
    const r = tryIt(()=>5);
    if (r.ok) {
        console.log(r.value + 1);
    } else {
        console.log(r.error);
    }
};
part8();
const part9 = ()=>{
    const list = [
        1,
        2,
        3
    ].map((n)=>n % 2 ? {
            k: "odd",
            n
        } : {
            k: "even",
            h: n / 2
        });
    for (const l of list){
        console.log(l.k === "odd" ? l.n : l.h);
    }
};
part9();
const part10 = ()=>{
    function r(k) {
        return k > 0 ? {
            ok: true,
            v: k
        } : {
            ok: false,
            e: "no"
        };
    }
    const x = r(2);
    if (!x.ok) {
        console.log(x.e);
    } else {
        console.log(x.v);
    }
    const y = r(-2);
    if (y.ok === false) {
        console.log(y.e);
    }
};
part10();
const part11 = ()=>{
    const xs = [
        {
            t: "c",
            r: 2
        },
        {
            t: "s",
            w: 3
        },
        {
            t: "c",
            r: 5
        }
    ];
    console.log(xs.reduce((a, s)=>a + (s.t === "c" ? s.r : s.w), 0));
    xs.push({
        t: "s",
        w: 9
    });
    console.log(xs.length, xs);
};
part11();
const part12 = ()=>{
    function step(n) {
        if (n > 2) {
            return {
                done: true,
                sum: n
            };
        }
        return {
            done: false,
            next: n + 1
        };
    }
    let cur = step(0);
    while(!cur.done){
        cur = step(cur.next);
    }
    console.log(cur.sum);
};
part12();
const part13 = ()=>{
    const E = {
        a: "A",
        b: "B"
    };
    function f(k) {
        if (k) {
            return {
                t: E.a,
                x: 1
            };
        }
        return {
            t: E.b,
            y: "q"
        };
    }
    const v = f(false);
    console.log(v.t === E.a ? v.x : v.y);
};
part13();
const part14 = ()=>{
    function r(k) {
        if (k) {
            return {
                code: 200,
                v: 1
            };
        }
        return {
            code: 404,
            e: "no"
        };
    }
    const x = r(false);
    if (x.code === 200) {
        console.log(x.v);
    } else {
        console.log(x.e);
    }
};
part14();
const part15 = ()=>{
    function r(k) {
        if (k) {
            return {
                ok: "y",
                v: 1
            };
        }
        return {
            ok: "n",
            e: "no"
        };
    }
    const f = (x)=>{
        if (x.ok === "n") {
            return x.e;
        }
        return x.v + 1;
    };
    console.log(f(r(true)), f(r(false)));
};
part15();
const inc = (by)=>({
        type: "inc",
        by
    });
const reset = ()=>({
        type: "reset"
    });
const reduce = (s, a)=>{
    switch(a.type){
        case "inc":
            return s + a.by;
        case "reset":
            return 0;
    }
};
console.log([
    inc(2),
    inc(3),
    reset(),
    inc(1)
].reduce(reduce, 0));
async function load(ok) {
    if (!ok) {
        return {
            status: "error",
            message: "nope"
        };
    }
    return {
        status: "ok",
        data: [
            1,
            2
        ]
    };
}
async function main2() {
    for (const b of [
        true,
        false
    ]){
        const r = await load(b);
        if (r.status === "ok") {
            console.log(r.data.length);
        } else {
            console.log(r.message);
        }
    }
}
main2();
