class P {
    n;
    constructor(n){
        this.n = n;
    }
}
function first(p) {
    const v = p;
    v[1] = "changed";
    return v;
}
function swap(p, x) {
    const v = p;
    v[0] = x;
    v[1]++;
    return v[0];
}
function call(mk, a) {
    const v = mk();
    v[0] = a;
    return v;
}
class Box {
    p;
    constructor(p){
        this.p = p;
    }
    full() {
        return this.p;
    }
}
function nested(p) {
    const v = p;
    v[0][1] = 7;
}
function same(p) {
    return p === p;
}
const a = [
    1,
    "x"
];
const ra = first(a);
console.log(a[1], ra[0], ra[1]);
const s = [
    "s",
    "x"
];
const rs = first(s);
console.log(s[1], rs[1]);
const o = [
    new P(3),
    "x"
];
const ro = first(o);
ro[0].n = 4;
ro[0] = new P(9);
console.log(JSON.stringify(o), ro[0] === o[0]);
const q = [
    3,
    1
];
console.log(swap(q, 5), JSON.stringify(q));
const q2 = [
    new P(1),
    1
];
console.log(swap(q2, new P(6)).n, JSON.stringify(q2));
const kept = [
    1,
    "k"
];
const c = call(()=>kept, 8);
console.log(JSON.stringify(kept), JSON.stringify(c));
const b = new Box([
    "t",
    1
]);
const bf = b.full();
bf[1] = 5;
bf[0] = "u";
console.log(JSON.stringify(b.p));
const n = [
    [
        1,
        2
    ],
    "n"
];
nested(n);
console.log(JSON.stringify(n));
console.log(same([
    1,
    "a"
]), same([
    "a",
    "a"
]));
const sum = (()=>{
    let t = 0;
    for(let i = 0; i < 1000; i++){
        const p = [
            i,
            "x"
        ];
        t += first(p)[0];
    }
    return t;
})();
console.log(sum);
