// Node twin of element_index_narrowing.velt: prints its .out.

const p = [
    "a",
    1
];
console.log(p[0] === null ? "none" : p[0].length);
if (p[0]) {
    console.log(p[0].toUpperCase());
}
if (p[0] != null && p[0].length > 0) {
    console.log("long");
}
const q = [
    "s",
    {
        v: "x"
    }
];
console.log(typeof q[0] === "string" ? q[0].length : q[0] + 1);
if (q[1] !== undefined && q[1].v !== null) {
    console.log(q[1].v.length);
}
if (q[1]?.v) {
    console.log(q[1].v + "!");
}
q[0] = 5;
console.log(typeof q[0] === "string" ? "s" : q[0] + 1);
const arr = [
    "zz",
    null
];
if (arr[0] !== null) {
    console.log(arr[0].length);
}
if (arr[1] === null) {
    console.log("null at 1");
} else {
    console.log(arr[1].length);
}
const o = {
    t: [
        3,
        "k"
    ]
};
if (o.t[0] !== null) {
    const n = o.t[0];
    console.log(n + 1);
    o.t[0] = null;
    console.log(o.t[0]);
}
function f(t, xs) {
    if (t !== null && t[0] > 0) {
        return String(t[1]);
    }
    if (xs[0] !== null && xs[0][1] !== null) {
        return xs[0][1].toUpperCase();
    }
    return "-";
}
console.log(f([
    1,
    2
], []), f(null, [
    [
        1,
        "up"
    ]
]), f(null, [
    [
        1,
        null
    ]
]), f(null, [
    null
]));
class C {
    pair = [
        null,
        2
    ];
    read() {
        if (this.pair[1] === null) {
            return 0;
        }
        return this.pair[1] * 2;
    }
}
console.log(new C().read());
function swap(t) {
    if (t[0] !== null) {
        [t[0], t[1]] = [
            t[1],
            t[0]
        ];
        return t[0] === null ? "swapped" : t[0];
    }
    return "none";
}
console.log(swap([
    "a",
    null
]), swap([
    "a",
    "b"
]), swap([
    null,
    "b"
]));
function loop(t) {
    let n = 0;
    while(t[0] !== null){
        n += t[0].length;
        t[0] = n < 5 ? t[0] + "xx" : null;
    }
    return n;
}
console.log(loop([
    "a"
]));
const e = [
    "s",
    1
];
if (typeof e[0] === "string") {
    console.log(e[0].length);
}
const r = {
    "0": "zero"
};
if (r[0] !== null && r[0] !== undefined) {
    console.log(r[0].length);
}
const rs = [
    {
        ok: true,
        v: 1
    },
    {
        ok: false,
        e: "bad"
    }
];
console.log(rs[0].ok ? rs[0].v : rs[0].e, rs[1].ok ? rs[1].v : rs[1].e);
const [h, i] = p;
console.log(h, i);
class A0 {
    a = 1;
}
const m = [
    new A0(),
    1
];
console.log(m[0] instanceof A0 ? m[0].a : m[0].length);
