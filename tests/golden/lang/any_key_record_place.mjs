const sy = Symbol("x");
const plain = {};
plain[sy] = 7;
const back = {
    alpha0: 1,
    beta: 2
};
let k = "alph" + "a" + 0;
let ks = [
    "alph" + "a" + 0,
    sy,
    3
];
const p = new Proxy(back, {
    get (t, key) {
        k = "gone" + Math.random();
        ks = [];
        ks.push("z" + Math.random());
        return key === "alpha0" ? 10 : key === "beta" ? 20 : typeof key === "symbol" ? 30 : 40;
    },
    has (t, key) {
        k = 5;
        ks.length = 0;
        return key === "alpha0";
    },
    deleteProperty (t, key) {
        k = "x" + Math.random();
        ks.length = 0;
        console.log("del", String(key));
        return true;
    }
});
console.log(p[k]);
k = "bet" + "a";
console.log(p[k]);
ks = [
    "alph" + "a" + 0
];
console.log(p[ks[0]]);
k = "alph" + "a" + 0;
console.log(k in p);
ks = [
    "alph" + "a" + 0
];
console.log(ks[0] in p);
k = "alph" + "a" + 0;
delete p[k];
ks = [
    "alph" + "a" + 0
];
delete p[ks[0]];
k = "alph" + "a" + 0;
console.log(back[k], back[k], back[k] ?? 0, k in back);
back[k] += 4;
back[k]++;
console.log(back[k]);
const o = {
    key: "be" + "ta"
};
console.log(back[o.key], delete back[o.key], back[o.key]);
const m = {
    toString () {
        return "alpha0";
    }
};
console.log(back[m]);
k = sy;
console.log(plain[k], back[k]);
const strs = {
    a1: "one" + 1
};
const q = "a" + 1;
let got = strs[q];
strs[q] = "two";
console.log(got, strs[q], k === sy);
const self = {};
self["n" + 1] = "n" + 1;
console.log(self[self["n" + 1]]);
self[self["n1"]] = 4;
console.log(self["n1"]);
delete self["n1"];
console.log(self["n1"]);
