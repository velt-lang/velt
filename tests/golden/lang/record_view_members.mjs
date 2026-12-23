// Node twin of record_view_members.velt.
const m = {
    s: "abc",
    n: 2,
    extra: true
};
const k = (m.n ?? 0) + 1;
console.log(k, m.s.length, m.extra, m.g === undefined);
m.g = (x)=>x + 1;
console.log(m.g(3), m.g?.(4), m.g ? m.g(5) : 0);
m.n = undefined;
console.log(m.n, m.n ?? "none");
function twice(x) {
    return x.n === undefined ? -1 : x.n * 2;
}
console.log(twice({
    s: ""
}), twice({
    s: "",
    n: 4,
    q: 1
}));
if (m.n !== undefined) {
    console.log(m.n + 1);
}
const bag = {
    z: 1
};
bag.n = 3;
console.log((bag.n ?? 0) + 1, bag.z, Object.keys(bag).join());
function value(o) {
    const t = o.tag;
    console.log(t);
    return o.w ?? o.v;
}
console.log(value({
    v: 1,
    tag: "x",
    more: 2
}), value({
    v: "s",
    w: "ww",
    tag: "y"
}).length);
class Holder {
    o;
    constructor(o){
        this.o = o;
    }
    get() {
        return this.o.v;
    }
    set(v) {
        this.o.v = v;
        return this;
    }
    read() {
        const get = ()=>this.o.w;
        return get();
    }
}
console.log(new Holder({
    v: 1,
    tag: ""
}).set(5).get() + 1, new Holder({
    v: "a",
    tag: "",
    w: "b"
}).read());
async function later(o) {
    await null;
    return o.v;
}
console.log(await later({
    v: [
        1,
        2
    ],
    tag: ""
}));
function sizeArrays(os) {
    return os.length;
}
function firstArrays(os) {
    return os[0].v;
}
function wrapArrays(v) {
    return {
        v,
        k: "extra"
    };
}
function wrapAllArrays(vs) {
    return vs.map((v)=>wrapArrays(v));
}
function fArrays(m) {
    if (typeof m.n === "number") {
        return "n" + (m.n + 1);
    }
    if (typeof m.s !== "undefined") {
        return "s" + m.s.length;
    }
    return "none";
}
function arrays() {
    const xs = [
        {
            v: 1
        },
        {
            v: 2,
            z: "more"
        }
    ];
    console.log(sizeArrays(xs), sizeArrays(xs), firstArrays(xs) + 1);
    const ws = wrapAllArrays([
        "a",
        "bc"
    ]);
    console.log(ws.length, ws[1].v.length, ws[1]["k"]);
    const nested = [
        {
            v: {
                v: "deep"
            }
        }
    ];
    console.log(firstArrays(nested).v.toUpperCase(), sizeArrays(nested));
    const w = {
        list: wrapAllArrays([
            "q"
        ])
    };
    w.inner = wrapArrays("in");
    console.log(w.inner.v.length, w.list[0].v.length);
    console.log(fArrays({
        n: 1
    }), fArrays({
        s: "abc"
    }), fArrays({
        other: 3
    }));
    const m = {
        s: "x"
    };
    m.n ??= 7;
    m.n += 1;
    m.n++;
    console.log(m.n, m.n.toFixed(1), Object.keys(m).join());
    m.n ??= 1;
    console.log(m.n);
    const byKey = new Map([
        [
            "a",
            xs
        ]
    ]);
    for (const [k, os] of byKey){
        console.log(k, os.map((o)=>o.v).join("-"));
    }
}
arrays();
function compound() {
    const m = {
        on: false,
        count: 2
    };
    m.count += 3;
    m.count++;
    m.count *= 2;
    m.s ||= "dflt";
    console.log(m.count, m.s.length);
    m.s += "!";
    console.log(m.s.toUpperCase());
    m.xs ??= [];
    m.xs.push(4);
    m.xs = [
        ...m.xs,
        5
    ];
    console.log(m.xs.length, m.xs);
    m.n ??= Number("7");
    m.n -= 1;
    console.log(m.n);
    m.on ||= true;
    m.on &&= m.n > 100;
    console.log(m.on, Object.keys(m).join());
    const xs = [
        m
    ];
    let i = 0;
    i++;
    m.count += 1;
    console.log(i, m.count);
    const key = "count";
    m["count"] += 10;
    m["n"] ??= 3;
    console.log(m[key], m["n"]);
    m.extra = 5;
    console.log(m.extra === 5);
}
compound();
function maybeFilled(k) {
    return k > 1 ? k : undefined;
}
function filled() {
    const m = {
        s: null
    };
    m.n ??= maybeFilled(1);
    console.log(m.n === undefined, m.n);
    m.n ??= maybeFilled(5);
    if (m.n !== undefined) {
        m.n += 1;
        console.log(m.n);
    }
    m.n = undefined;
    console.log(m.n ?? "gone", "n" in m);
    m.s ??= "now";
    console.log(m.s.length);
    m.s = null;
    console.log(m.s, m.s ?? "nul");
    m.b ??= {
        k: 1
    };
    m.b.k += 4;
    console.log(m.b.k);
}
filled();
function gValues(q, k) {
    q[k] ??= "dyn";
    return q[k];
}
function values() {
    const m = {
        s: null,
        on: true
    };
    const a = m.xs ??= [];
    a.push(1);
    console.log(m.xs.length, a === m.xs);
    const n = (m.n ||= 4) + 1;
    console.log(n, m.n);
    const s = (m.s ??= "t").length;
    console.log(s, m.s);
    const z = m.on &&= false;
    console.log(z, m.on);
    m.n &&= undefined;
    console.log(m.n ?? "none");
    const r = {};
    r.a ??= [];
    r.a.push(3);
    (r.b ??= []).push(1, 2);
    console.log(r);
    const c = {};
    for (const w of [
        "x",
        "y",
        "x"
    ]){
        c[w] ??= 0;
        c[w] += 1;
    }
    console.log(c);
    console.log(gValues(m, "zz"), Object.keys(m).join());
}
values();
let calls = 0;
function valOnce(k) {
    calls++;
    return k;
}
function fillOnce(q, by) {
    q.n ??= by;
    return q.n;
}
function once() {
    const m = {
        s: null,
        on: false
    };
    m["n"] ??= valOnce(3);
    m["n"] ??= valOnce(4);
    console.log(m["n"], calls);
    m.n = undefined;
    m.n ??= valOnce(9);
    console.log(m.n, calls);
    m.on ??= true;
    m.on ||= valOnce(1) > 0;
    console.log(m.on, calls);
    m.f ??= (x)=>x * 2;
    console.log(m.f(4));
    const got = m["xs"] ??= [
        valOnce(1),
        2
    ];
    console.log(got.length, m.xs, calls);
    console.log(fillOnce({
        s: "",
        on: true
    }), fillOnce({
        s: "",
        on: true
    }, 2), fillOnce(m, 5));
    const a = {};
    a.n ??= 2;
    a.z ??= "q";
    console.log(a.n, a.z, a);
    const u = {
        n: 0,
        t: ""
    };
    u.n ||= 6;
    u.t ||= "tt";
    u.n *= 2;
    u.q ??= "qq";
    console.log(u.n, u.t, u.q.length, u);
}
once();
