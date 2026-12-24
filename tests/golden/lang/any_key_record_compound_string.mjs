const keys = [
    "a",
    "b",
    1,
    "zz"
];
const r = {
    a: 1,
    b: 2,
    "1": 3
};
for (const k of keys){
    r[k] += 2;
    r[k]++;
    --r[k];
    const n = 3;
    r[k] *= n;
}
console.log(JSON.stringify(r), Object.keys(r).join());
let g = "a";
const other = ()=>{
    g = "b";
    return 5;
};
r[g] += other();
r[g] += 1;
console.log(JSON.stringify(r));
async function late(k) {
    r[k] += await Promise.resolve(4);
    r[k] -= 1;
}
await late("a");
console.log(r.a);
const t = {
    a: "x"
};
const ka = "a";
t[ka] += "y";
const w = 5;
t[ka] += w;
console.log(t.a);
const log = [];
const p = new Proxy(r, {
    get (o, k) {
        log.push("get " + String(k));
        return o[k];
    },
    set (o, k, v) {
        log.push("set " + String(k));
        o[k] = v;
        return true;
    }
});
const pr = p;
pr[ka] += 1;
pr[ka]++;
console.log(log.join(), r.a);
