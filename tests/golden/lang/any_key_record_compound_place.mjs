const u = (n)=>[
        "al" + "pha",
        "be" + "ta",
        "x"
    ][n];
const ks = [
    u(0),
    u(1),
    5,
    true,
    null,
    {
        toString () {
            calls++;
            return "alpha";
        }
    }
];
let calls = 0;
const r = {
    alpha: 1,
    beta: 2,
    "5": 5,
    true: 1,
    null: 0
};
for(let i = 0; i < ks.length; i++){
    r[ks[i]] += 1;
    r[ks[i]] *= 2;
    r[ks[i]]++;
    ++r[ks[i]];
    r[ks[i]]--;
}
console.log(r, calls);
for (const k of ks){
    r[k] += 1;
    r[k]--;
    r[k] -= 3;
    r[k]++;
}
console.log(r, calls);
const n = 4;
for(let i = 0; i < 2; i++){
    const k = ks[i];
    r[k] += n;
    r[k] += n;
    r[k] **= 2;
}
console.log(r);
const o = {
    r,
    k: ks[0],
    ks,
    at: {
        i: 1
    }
};
o.r[o.k] += 1;
o.r[o.k] += 1;
o.r[o.ks[0]] += 1;
o.r[o.ks[o.at.i]] += 1;
r[ks[o.at.i]] += 1;
console.log(r);
let k2 = "be" + "ta";
const chg = ()=>{
    k2 = "al" + "pha";
    return 1;
};
r[k2] += chg();
r[k2] += chg();
r[k2] += 1;
console.log(r);
console.log(r[k2] += 1, r[ks[1]] += 1, r[ks[1]]++, ++r[ks[0]], r[ks[0]] = 7);
try {
    const miss = "no" + "ne";
    r[miss] += 1;
    console.log(r[miss]);
} catch (e) {
    console.log("threw");
}
let grow = [
    u(0)
];
for(let i = 0; i < 3; i++){
    r[grow[i]] += 1;
    grow.push(u(i % 2));
}
console.log(r, grow.length);
class C {
    m = {
        alpha: 1
    };
    ks = [
        u(0)
    ];
    go(i) {
        this.m[this.ks[i]] += 1;
        this.m[this.ks[i]] += 1;
        this.m[this.ks[i]]++;
        return this.m;
    }
}
console.log(new C().go(0));
function g(m, ks, d) {
    for(let i = 0; i < ks.length; i++){
        m[ks[i]] += d;
        m[ks[i]] -= 1;
    }
    return m;
}
console.log(g({
    alpha: 1,
    beta: 1
}, [
    u(0),
    u(1),
    u(0)
], 2.5));
