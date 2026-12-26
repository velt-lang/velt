class K {
    n;
    constructor(n){
        this.n = n;
    }
}
class C {
    k = [];
    s = [];
}
function stores() {
    const c = new C();
    const a = c;
    const x = [
        1,
        2,
        3
    ];
    a.k = x;
    const k = new K(1);
    c.k[1] = k;
    console.log(x[1] === k, c.k[1] === k);
    k.n = 7;
    console.log(x[1].n, c.k[1].n);
    c.k[1] = new K(2);
    console.log(k.n, x[1].n, x[2]);
    x[0] = new K(9);
    console.log(c.k[0].n);
    c.k[2] = c.k[0];
    console.log(x[2] === x[0], x[2].n);
    function put(l, i, v) {
        l[i] = v;
        l.push(v);
    }
    put(c.k, 0, k);
    console.log(x.length, x[0].n, x[3].n);
    let total = 0;
    for (const e of c.k)total += e.n;
    console.log(total);
    function cut(l) {
        try {
            l.length = 2;
            l.push(k);
            l[0] = new K(3);
        } catch (e) {
            console.log("no");
        }
    }
    const z = [
        true,
        "a",
        5
    ];
    a.k = z;
    cut(c.k);
    console.log(z.length, z[0].n, z[1], z[2].n);
}
function lengths() {
    const c = new C();
    const a = c;
    const x = [
        1,
        2,
        3
    ];
    a.k = x;
    c.k.push(new K(4), new K(5));
    console.log(x.length, x[3].n, x[4].n, x[0]);
    c.k.push(...[
        new K(6),
        new K(7)
    ]);
    console.log(x.length, x[6].n);
    c.k.length = 4;
    console.log(x.length, c.k.length, c.k[3].n);
    console.log(c.k.pop().n, x.length);
    c.k.length = 1;
    console.log(x.length, x[0]);
    c.k.length = 0;
    console.log(x.length);
    c.k.push(new K(8));
    console.log(x[0].n, c.k[0].n, x.length);
    const y = [
        1,
        "p",
        2
    ];
    a.s = y;
    c.s[2] = "q";
    c.s.length = 3;
    console.log(c.s[1], c.s[2], y[0]);
    c.s.length--;
    console.log(y.length, y[0], y[1]);
}
function inTry() {
    const items = [
        1,
        2,
        3
    ];
    const c = new C();
    const a = c;
    a.k = items;
    try {
        c.k[1] = new K(5);
        console.log(items[1].n, items[0], items[2]);
        c.k.push(new K(6));
        console.log(items.length, items[3].n);
        console.log(c.k[1].n, c.k[3].n);
    } catch (e) {
        console.log(e.message);
    }
    for(let i = 0; i < 3; i++)c.k[i] = new K(i);
    let s = 0;
    for (const x of c.k)s += x.n;
    console.log(s, c.k.length);
}
function casts() {
    const items = [
        1,
        2,
        3
    ];
    const k = items;
    k[2] = "z";
    console.log(items[0], items[1], items[2]);
    const n = items;
    n[0] = {
        v: 4
    };
    n[0].v = 5;
    console.log(items[0].v, items[1]);
    const e = [];
    const m = e;
    m.push("a");
    m[1] = "b";
    console.log(e.length, e[0], e[1]);
}
function traps() {
    const x = [
        1,
        2
    ];
    const p = new Proxy(x, {
        set (t, k, v) {
            console.log("set", String(k));
            t[k] = v;
            return true;
        },
        get (t, k) {
            return t[k];
        }
    });
    const c = new C();
    const a = c;
    a.s = p;
    c.s[1] = "b";
    c.s.length = 1;
    console.log(x.length, x[0]);
    c.s.push("d");
    console.log(x.length, x[1]);
}
stores();
lengths();
inTry();
casts();
traps();
