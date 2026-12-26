function both(k) {
    const xs = [
        1,
        2,
        3
    ];
    const a = xs;
    const u = a;
    u[0] = 10;
    xs[1] = 20;
    a[2] = 30;
    console.log(xs.join(), u.join(), a.join());
    for(let i = 0; i < u.length; i++){
        u[i] = u[i] + k;
    }
    console.log(xs.join(), u.join());
    for(let i = 0; i < xs.length; i++){
        xs[i] += 1;
    }
    console.log(xs.join(), u.join());
    u[u.length] = 7;
    xs[xs.length] = 8;
    console.log(xs.join(), u.join(), a.length);
    u.fill(5, 1, 3);
    xs.fill(6, 3);
    console.log(xs.join(), u.join());
    u[1] = u[2] = 9;
    [u[0], u[4]] = [
        u[4],
        u[0]
    ];
    console.log(xs.join(), u.join());
}
class P {
    n = 1;
}
function objects() {
    const ps = [
        new P(),
        new P()
    ];
    const a = ps;
    const q = a;
    q[0].n = 5;
    q[1] = new P();
    q[1].n += 3;
    ps[0].n += 1;
    console.log(ps.map((p)=>p.n).join(), q.map((p)=>p === null ? 0 : p.n).join(), ps[1] === q[1]);
    const plain = [
        null,
        null
    ];
    for(let i = 0; i < 2; i++){
        plain[i] = ps[i];
        plain[i].n *= 2;
    }
    console.log(ps[0].n, plain[1].n);
}
function nested() {
    const g = [
        [
            1,
            2
        ],
        [
            3,
            4
        ]
    ];
    const a = g;
    const h = a;
    h[1][0] = 9;
    g[0][1] = 8;
    h[0] = [
        7,
        7
    ];
    g[1][1] += 1;
    console.log(JSON.stringify(g), JSON.stringify(h));
    let s = 0;
    const ks = new Array(5).fill(1);
    for(let i = 0; i < 5; i++){
        ks[i] = i;
        ks[i] += 1;
        s += ks[i];
    }
    console.log(s, ks.join());
}
function swap(k) {
    let v = [
        0,
        0,
        0
    ];
    const src = [
        4,
        5,
        6
    ];
    const a = src;
    for(let i = 0; i < 3; i++){
        if (i === k) {
            v = a;
        }
        v[i] = i * 100;
    }
    console.log(v.join(), src.join());
}
both(1);
objects();
nested();
swap(1);
swap(5);
