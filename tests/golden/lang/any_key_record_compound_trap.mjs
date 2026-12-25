let ks = [
    "al" + "pha",
    "be" + "ta"
];
const back = {
    alpha: 1,
    beta: 2
};
const o = {
    r: back,
    k: "al" + "pha"
};
const p = new Proxy(back, {
    get (t, key) {
        ks.length = 0;
        ks.push("z" + key.toString());
        o.k = "gone" + 1;
        return t[key];
    },
    set (t, key, v) {
        ks = [
            "al" + "pha",
            "be" + "ta"
        ];
        console.log("set", String(key), v);
        t[key] = v;
        return true;
    }
});
p[ks[0]] += 1;
p[ks[1]] += 1;
p[ks[0]]++;
o.r = p;
o.r[o.k] += 1;
const k = "be" + "ta";
o.r[k] += 1;
p[k] += 2;
p[k]++;
console.log(back, ks);
o.r = back;
