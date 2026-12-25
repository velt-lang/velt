function mk(n) {
    if (n > 0) {
        return {
            a: n,
            b: 1
        };
    }
    return {
        a: n
    };
}
function t1() {
    const k = [
        1
    ].length;
    const rows = [
        {
            x: mk(0)
        },
        {
            x: mk(2)
        }
    ];
    rows[1].x.a = 7;
    rows[k].x.a = 8;
    rows[0].x.a = rows[k].x.a + 1;
    console.log(JSON.stringify(rows));
    const us = [
        mk(0),
        mk(1)
    ];
    us[k].a = us[0].a + 1;
    us[0].a += 5;
    console.log(us);
}
t1();
function t2() {
    const u = mk(1);
    u.a++;
    u.a += 4;
    ++u.a;
    const r = u.a++;
    const q = --u.a;
    console.log(u, r, q);
    const s = u.a = 3;
    const t = u.a *= 2;
    console.log(s, t, u.a);
    let v = mk(0);
    v.a -= 1;
    v = mk(5);
    v.a **= 2;
    console.log(v);
}
t2();
function t3() {
    class C {
        u = mk(1);
        m = new Map([
            [
                "k",
                mk(2)
            ]
        ]);
        bump() {
            this.u.a++;
            this.u.a += 2;
            this.m.get("k").a = 9;
        }
    }
    const c = new C();
    c.bump();
    console.log(c.u, c.m);
    let calls = 0;
    const o = mk(3);
    const get = ()=>{
        calls++;
        return o;
    };
    get().a = 1;
    get().a += 1;
    get().a++;
    console.log(o, calls);
}
t3();
function t4() {
    let i = 0;
    const us = [
        mk(0),
        mk(1),
        mk(2)
    ];
    us[i++].a = i;
    us[i++].a = i;
    us[i++].a += 10;
    console.log(us, i);
    let u = mk(1);
    const old = u;
    const f = ()=>{
        u = mk(9);
        return 4;
    };
    u.a = f();
    console.log(old, u);
}
t4();
function t5() {
    function text(n) {
        if (n > 0) {
            return {
                s: "x",
                b: true
            };
        }
        return {
            s: "y"
        };
    }
    const u = text(1);
    u.s += "z";
    u.s += 1;
    u.s = u.s + u.s;
    console.log(u);
    const xs = [
        text(0)
    ];
    xs[0].s += "q";
    console.log(xs);
    const t = [
        {
            k: "p",
            v: 1
        },
        {
            k: "q",
            v: 2,
            w: ""
        }
    ];
    for (const x of t){
        x.v++;
        if (x.k === "q") {
            x.w = "set";
        }
    }
    console.log(t);
}
t5();
function t7() {
    function orNull(n) {
        if (n > 0) {
            return {
                a: n,
                b: 1
            };
        }
        if (n < 0) {
            return null;
        }
        return {
            a: n
        };
    }
    const u = orNull(1);
    if (u) {
        u.a = 5;
        u.a++;
    }
    console.log(u);
    const xs = [
        orNull(1),
        orNull(-1)
    ];
    xs[0].a = 2;
    if (xs[0] !== null) {
        xs[0].a++;
    }
    console.log(xs);
}
t7();
