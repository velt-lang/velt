// The Node twin of tuple_returned_no_view.velt.
const held = {
    at: [
        1,
        2
    ],
    z: 1
};
console.log(held.at[1]);
function pair(x) {
    return [
        x,
        x + 1
    ];
}
const p = pair(1);
const a = p;
const other = a;
other[1] = 20;
a[0] = 10;
const [p0, p1] = p;
console.log(p0, p1, p[0], a === p);
console.log(pair(9)[1]);
const c = pair(2);
const set = (x)=>{
    c[0] = x;
};
set(30);
const change = (t)=>{
    t[1] = 40;
};
change(c);
console.log(c[0], c[1], c);
const made = pair(3);
const seen = new Proxy({
    at: made
}, {
    get (t, k) {
        made[0] += 100;
        return Reflect.get(t, k);
    }
});
const [s0, s1] = seen.at;
console.log(s0, s1, made[0]);
const over = new Proxy(pair(4), {
    get (t, k) {
        return k === "0" ? "trapped" : Reflect.get(t, k);
    }
});
console.log(over[0], over[1]);
const list = [
    pair(5)
];
const again = list[0];
again[1] = 50;
const [l0, l1] = list[0];
console.log(l0, l1, list);
function through(x) {
    const r = x;
    r[0]++;
    return r;
}
const t = pair(6);
const u = through(t);
u[1] = 60;
const [t0, t1] = t;
console.log(t0, t1, u === t);
function kept(x) {
    const out = [
        0,
        0
    ];
    out[0] = x;
    out[1] = x * 2;
    return out;
}
function chain(x) {
    const r = kept(x);
    if (x > 3) {
        return pair(x);
    }
    return r;
}
function maybe(x, given) {
    if (given) {
        return x;
    }
    return [
        7,
        8
    ];
}
function viaLocal(x) {
    const v = x;
    return v;
}
function param(x) {
    return x;
}
function fib(n) {
    if (n === 0) {
        return [
            0,
            1
        ];
    }
    const [x, y] = fib(n - 1);
    return [
        y,
        x + y
    ];
}
const src = [
    1,
    2
];
const v = maybe(src, true);
src[0] = 40;
const [m0, m1] = maybe(src, true);
const [n0, n1] = maybe(src, false);
console.log(m0, m1, n0, n1, v === viaLocal(src));
v[1] = 50;
const [q0, q1] = viaLocal(src);
src[0] = 60;
const [r0, r1] = param(v);
console.log(q0, q1, r0, r1, src);
for(let i = 2; i < 5; i++){
    const [x, y] = chain(i);
    const [f, g] = fib(i);
    console.log(x, y, f, g);
}
let m = pair(1);
m = viaLocal(src);
src[1] = 99;
console.log(m[1]);
function nest(x, i) {
    return [
        "n",
        x,
        pair(i)
    ];
}
const nested = nest(src, 4);
src[0] = 1234;
const [name, [w0], [z0]] = nested;
console.log(name, w0, z0);
async function later() {
    await null;
    return pair(8);
}
later().then(([x, y])=>console.log(x, y));
console.log(viaLocal(src)[0], maybe(src, true)[1], maybe(src, false)[1]);
