// Node twin of recursive_one_shape.velt: prints its .out.

const x = {
    v: 1,
    next: {
        v: 2,
        next: null
    }
};
const y = x;
console.log(y);
y.next.v = 7;
console.log(x.next === y.next, x);
const m = y;
console.log(m === x, m.next?.v);
const xs = [
    x,
    {
        v: 5,
        next: null
    }
];
const ys = xs;
ys.push({
    v: 6,
    next: y
});
console.log(xs.length, xs[2].next?.v);
const r = {
    a: x
};
const mp = new Map([
    [
        "k",
        x
    ]
]);
const mq = mp;
console.log(r.a.v, mq.get("k")?.next?.v);
function sum(n) {
    return n ? n.v + sum(n.next) : 0;
}
console.log(sum(x), sum(xs[2]), [
    x,
    y
].map((n)=>n.v));
const a1 = {
    b: {
        s: "in"
    },
    n: 1
};
a1.b.a = a1;
const a2 = a1;
console.log(a2.b.a?.b.s, a2.b.a === a1);
a1.b.a = undefined;
const t1 = {
    kids: [
        {
            kids: [],
            id: "c"
        }
    ],
    id: "p"
};
const t2 = t1;
console.log(t2, t2.kids[0].id);
const u = {
    v: 1,
    next: "end"
};
const w = u;
console.log(w);
function show(t) {
    return typeof t === "string" ? t : t.v + ">" + (t.next === null ? "nil" : show(t.next));
}
console.log(show(u), show(w));
const us = [
    u,
    "s"
];
const ws = us;
console.log(ws.map(show));
ws.push({
    v: 9,
    next: null
});
console.log(us.length, show(us[2]));
const um = new Map([
    [
        "k",
        u
    ]
]);
const wm = um;
const k = wm.get("k");
if (k !== undefined && typeof k !== "string") {
    k.v = 42;
}
console.log(typeof u !== "string" && u.v, um);
const w1 = {
    tag: "w",
    of: [
        1,
        {
            tag: "w",
            of: []
        }
    ]
};
const w2 = w1;
w2.of.push(2);
console.log(w1.of.length, w2);
const n1 = {
    of: {
        held: 7
    },
    up: null
};
const n2 = {
    of: {
        held: 8
    },
    up: n1
};
const s1 = {
    of: {
        held: "seven"
    },
    up: null
};
n1.of.held += 1;
console.log(n2, s1, n2.up === n1, s1.of.held.length);
