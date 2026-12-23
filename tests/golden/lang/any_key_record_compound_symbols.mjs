let n = 0;
const sy = Symbol("t");
console.log(typeof sy);
class K {
    toString() {
        n++;
        return "k" + n;
    }
}
const k = new K();
const r = {
    k1: 10,
    k2: 20,
    k3: 30,
    k4: 40
};
r[k] += 1;
console.log(JSON.stringify(r), n);
r[k]++;
console.log(JSON.stringify(r), n);
--r[k];
console.log(JSON.stringify(r), n);
const s = {
    k7: "a",
    k9: "b"
};
s[k] += "tail";
console.log(JSON.stringify(s), n);
s[k] = s[k] + "x";
console.log(JSON.stringify(s), n);
console.log(JSON.stringify(r), n);
const y = r[k] += 1;
console.log(y, n);
const one = 1;
r[k] -= one;
console.log(n, Object.keys(r).length);
const o = {
    r: r,
    k: k
};
o.r[o.k] += 5;
console.log(n);
class H {
    r = {
        k18: 1
    };
    k = k;
    up() {
        this.r[this.k] += 1;
        this.r[this.k]++;
    }
}
const h = new H();
h.up();
console.log(JSON.stringify(h.r), n);
