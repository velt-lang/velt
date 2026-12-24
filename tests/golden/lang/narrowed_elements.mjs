// Node twin of narrowed_elements.velt.
const os = [
    {
        f: (x)=>x * 2,
        n: 1
    },
    {
        f: null
    }
];
if (os[0].f !== null) console.log(os[0].f(7));
if (os[0].f) console.log(os[0].f(8));
if (os[0].n !== undefined) {
    const n = os[0].n + 1;
    console.log(n);
}
console.log(os[1].f === null ? "none" : os[1].f(1));
const xs = [
    1,
    null,
    3
];
if (xs[0] !== null) {
    const q = xs[0] + 1;
    console.log(q, xs[1]);
}
const fs = [
    (x)=>x + 1
];
if (fs[0] !== null) console.log(fs[0](2));
const t = [
    {
        f: null
    },
    {
        f: (x)=>x
    }
];
if (t[1].f) console.log(t[1].f(8), t[0].f === null);
class C {
    rows = [
        "a",
        null
    ];
    first() {
        return this.rows[0] !== null ? this.rows[0].toUpperCase() : "-";
    }
}
console.log(new C().first());
if (xs[0] !== null) {
    xs.shift();
    console.log(xs[0]);
}
xs[0] = 5;
let i = 0;
if (xs[0] !== null) {
    xs[i] = null;
    console.log(xs[0]);
}
xs[0] = 6;
while(xs[0] !== null){
    console.log(xs[0] + 1);
    xs[0] = null;
}
