function t1() {
    const n = {
        b: 3
    };
    const xs = [
        {
            a: 1
        },
        {
            a: 2,
            ...n
        }
    ];
    console.log(xs);
    xs.push({
        a: 5
    });
    xs[1].a++;
    xs[0] = {
        a: 9
    };
    console.log(JSON.stringify(xs), xs.map((x)=>Object.keys(x).length));
    for (const x of xs){
        x.a += 1;
    }
    console.log(xs);
}
t1();
function t2() {
    const n = {
        b: 3
    };
    const o = {
        v: {
            a: 2,
            ...n
        },
        list: [
            {
                a: 1,
                ...n
            },
            {
                a: 2
            }
        ],
        s: "s"
    };
    console.log(o);
    o.v = {
        a: 7
    };
    o.v.a++;
    o.list[0].a = 4;
    console.log(o, JSON.stringify(o.list));
}
t2();
function t3() {
    const n = {
        b: 3
    };
    const known = {
        a: 1
    };
    let x = {
        a: 2,
        ...n
    };
    console.log(x);
    x.a = 5;
    console.log(x);
    x = known;
    x.a++;
    console.log(x, known, x === known);
    const k = [
        1
    ].length;
    let y = k > 0 ? {
        a: 2,
        ...n
    } : {
        a: 3
    };
    console.log(y);
    y = {
        a: 4
    };
    console.log(y);
}
t3();
function t4() {
    const n = {
        extra: true,
        o: "o"
    };
    const t = {
        kind: "x",
        f: (n)=>n + 1,
        ...n
    };
    console.log(t.f(1), Object.keys(t), t.o);
    const g = ()=>{
        t.kind = "y";
    };
    g();
    console.log(t.kind, JSON.stringify(t));
}
t4();
function t5() {
    const n = {
        b: [
            1
        ],
        m: "over"
    };
    const i = {
        a: 1,
        m: "first",
        ...n
    };
    console.log(i);
    const { a, ...rest } = i;
    console.log(a, rest);
    const c = {
        ...i,
        z: 1
    };
    console.log(c);
    const u = i;
    console.log(u.b, "b" in i);
}
t5();
function t6() {
    const n = {
        b: 3
    };
    let z = {
        a: 2,
        ...n
    };
    console.log(z);
    z = null;
    console.log(z);
    const w = {
        a: 2,
        ...n
    };
    console.log(w);
    const r = {
        a: 1,
        ...n
    };
    console.log(r);
    const p = {
        ...n
    };
    console.log(p);
    const as = [
        {
            a: 1,
            ...n
        }
    ];
    console.log(as);
}
t6();
function f(k) {
    const n = {
        b: k
    };
    const x = {
        a: 2,
        ...n
    };
    const show = ()=>console.log(x);
    show();
    x.a = 3;
    show();
}
f(1);
f(2);
