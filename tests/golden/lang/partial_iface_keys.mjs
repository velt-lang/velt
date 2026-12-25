class K {
    n = 4;
    status(c) {
        return c + this.n;
    }
}
const e = {
    n: 1
};
const a = e;
console.log("status" in a, Object.keys(a).join());
for(const k in a)console.log(k);
console.log(e, JSON.stringify(e), Object.keys(e), "status" in e, "n" in e);
for(const k in e)console.log(k);
function f(p) {
    return p.n ?? 0;
}
console.log(f(new K()));
const s = {};
s.status = (c)=>c * 2;
console.log(s.status?.(4), Object.keys(s));
const k = new K();
console.log(Object.keys(k), "status" in k, k);
const show = (x)=>console.log(Object.keys(x).join(), x.n);
show({
    ...e
});
show({
    ...k
});
show({
    ...e,
    z: 1
});
const kk = {
    ...k,
    status: (c)=>c
};
show(kk);
console.log(kk.status?.(9));
const { n, ...rest } = e;
console.log(n);
show(rest);
const { status, ...r2 } = k;
show(r2);
const back = {
    status: (c)=>c,
    n: 2
};
show({
    ...back
});
show(back);
