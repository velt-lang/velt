async function get(r, k) {
    const v = r[k];
    await Promise.resolve();
    r[k] = v + "!";
    return r[k];
}
function pick(r, k) {
    return r[k];
}
function put(r, k, v) {
    r[k] = v;
    delete r[String(k) + "x"];
}
class Box {
    r = {};
    set(k, v) {
        this.r[k] = v;
        return this;
    }
    get(k) {
        return this.r[k];
    }
    has(k) {
        return Object.hasOwn(this.r, k);
    }
}
const m = {
    "1": "one"
};
console.log(await get(m, 1), pick(m, 1));
put(m, 2, "two");
console.log(m);
const b = new Box();
b.set(5, [
    1
]).set(true, [
    2
]);
b.get(5)?.push(9);
console.log(b.r, b.has(5), b.has(6), b.get(7));
const ks = {
    k: 3
};
const cnt = {};
for (const w of [
    1,
    2,
    1,
    "x",
    1
]){
    cnt[w] = (cnt[w] ?? 0) + 1;
}
console.log(cnt);
const inc = (k)=>{
    cnt[k]++;
};
inc(1);
inc("x");
console.log(cnt, cnt[ks.k], cnt[ks["k"]]);
const fns = {
    "1": (n)=>n * 2
};
const one = 1;
console.log(fns[one](4), fns[one]?.(5));
const u = {};
u[one] = u[one] ?? "d";
console.log(u);
const an = {
    "1": {
        z: 1
    }
};
an[one].z = 5;
console.log(an, an[one].z);
const opt = cnt.x > 0 ? cnt : undefined;
console.log(opt?.[one]);
let nn = null;
console.log(cnt[nn], cnt[void 0]);
console.log([
    1,
    2,
    7
].map((k)=>cnt[k]));
const t = [
    1,
    2
];
cnt[t[0]] = t[1];
console.log(cnt);
