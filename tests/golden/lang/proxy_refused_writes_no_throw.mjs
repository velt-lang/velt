const r = new Proxy({ a: 1, b: 2 }, {
    set(t, k, v) {
        if (k === "no") {
            return false;
        }
        t[k] = v;
        return true;
    },
    deleteProperty(t, k) {
        return delete t[k];
    },
});
let n = 0;
const xs = [3, 1, 2].sort((x, y) => {
    r.a = x;
    n++;
    return x - y;
});
console.log(xs.join(), n > 0);
const byR = (a, b) => {
    r.b = a;
    return b - a;
};
console.log([1, 2, 3].sort(byR).join());
const m = new Map([["x", 1]]);
m.forEach((v, k) => {
    r[k] = v;
});
console.log(r.x, Object.keys(r).join());
delete r.x;
console.log(Object.keys(r).join());
const timer = new Promise((res) => {
    r.a = 9;
    res();
});
await timer;
console.log(r.a);
setTimeout(() => {
    r.a = 10;
    console.log("timer", r.a);
}, 1);
class Base {
    f(x) {
        return x.a;
    }
}
class Der extends Base {
    f(x) {
        x.a = 11;
        return x.a;
    }
}
const bs = [new Base(), new Der()];
console.log(bs.map((b) => b.f(r)).join());
const o = {
    toString() {
        r.a = 12;
        return "o" + r.a;
    },
};
console.log(`${o}`);
const s = [1, 2, 3].reduce((acc, v) => {
    r.a = v;
    return acc + r.a;
}, 0);
console.log(s);
function dflt(x, y = (x.a = 3)) {
    return y + x.a;
}
console.log(dflt(r));
const f = new Set();
f.add(() => {
    r.a = 20;
});
for (const g of f) {
    g();
}
console.log(r.a);
function cb(f) {
    f(null);
}
cb((e) => {
    r.a = 21;
});
console.log(r.a, JSON.stringify(r));
