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
    const u = mk(1);
    const w = mk(0);
    console.log({
        ...u
    }, {
        ...w
    }, {
        ...u,
        z: 1
    }, {
        z: 2,
        ...mk(1),
        a: 9
    }, {
        ...mk(0),
        b: 5
    });
    const c = {
        ...u,
        a: 7
    };
    c.a++;
    console.log(c, u, JSON.stringify({
        ...u,
        k: [
            1
        ]
    }));
}
t1();
function t2() {
    const us = [
        mk(0),
        mk(1),
        mk(2)
    ];
    console.log(us.map((u)=>({
            ...u,
            id: u.a + 1
        })));
    const f = (u)=>({
            ...u,
            a: u.a + 1
        });
    console.log(us.map(f), f(f(us[1])));
    const x = {
        ...us[2]
    };
    console.log(x, x === us[2]);
    let y = us[0];
    y = {
        ...us[1],
        a: 3
    };
    console.log(y);
    const g = (u)=>({
            ...u,
            b: 5
        });
    console.log(us.map(g));
    const h = us.map((u)=>({
            ...u
        }));
    console.log(h);
}
t2();
function t3() {
    function mk(c) {
        if (c) {
            return {
                k: "c",
                r: 2
            };
        }
        return {
            k: "s",
            w: 3,
            h: 4
        };
    }
    const area = (s)=>s.k === "c" ? s.r * s.r : s.w * s.h;
    for (const s of [
        mk(true),
        mk(false)
    ]){
        const t = {
            ...s
        };
        console.log(t, area(t));
        if (t.k === "s") {
            console.log(t.w);
        }
        const g = {
            ...s
        };
        console.log(area(g));
        const m = {
            ...s,
            name: "n"
        };
        console.log(m.name, m.k, m);
    }
}
t3();
function t4() {
    const u = mk(1);
    const w = mk(0);
    console.log(Object.keys(u), Object.keys(w), Object.keys(mk(2)).length);
    for(const k in u){
        console.log(k);
    }
    for(const k in w){
        if (k === "a") {
            console.log("in", k);
        }
    }
    console.log(Object.keys({
        ...u,
        z: 1
    }));
}
t4();
function t5() {
    const u = mk(1);
    console.log(Object.values(u), Object.entries(u), Object.entries(mk(0)).map(([k, v])=>k + v));
    let s = 0;
    for (const v of Object.values(mk(3))){
        s += v;
    }
    console.log(s);
}
t5();
function t6() {
    function mk(n) {
        if (n > 0) {
            return {
                a: n,
                b: 1
            };
        }
        if (n < 0) {
            return {
                a: n,
                c: "c"
            };
        }
        return {
            a: n
        };
    }
    for (const n of [
        0,
        1,
        -1
    ]){
        const u = mk(n);
        console.log({
            ...u
        }, {
            ...u,
            d: 1
        }, Object.keys(u));
    }
}
t6();
function t7() {
    let calls = 0;
    const log = [];
    function mk(n) {
        calls++;
        log.push("mk");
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
    const v = (s)=>{
        log.push(s);
        return 1;
    };
    console.log({
        ...mk(1),
        x: v("x"),
        y: v("y")
    }, calls, log.join());
    console.log(Object.keys(mk(1)), calls);
}
t7();
