const sy = Symbol("x");
const sz = Symbol("z");
const self = {
    n1: "n" + 1,
    u: undefined,
    z: null,
    o: {
        a: [
            1,
            2
        ]
    }
};
const back = {
    n1: 1,
    f: "f" + 2
};
let reads = 0;
const p = new Proxy(back, {
    get (t, key) {
        reads++;
        if (key === "bad") {
            throw new Error("bad " + String(key));
        }
        return key === "n1" ? "ten" + reads : undefined;
    },
    set (t, key, v) {
        if (key === "bad") {
            throw new Error("set");
        }
        t[key] = v;
        return true;
    }
});
const ks = [
    "n1",
    "u",
    "z",
    "o",
    "none",
    5,
    true,
    null
];
for (const k of ks){
    console.log(self[k], self[k] ?? "d", k in self, self[k] === undefined, typeof self[k], self[k]?.a);
}
for (const k of ks.slice(0, 5)){
    console.log(p[k], p[k] ?? "d");
}
const s1 = sy;
self[s1] = [
    1
];
console.log(self[s1], self[s1] ?? "d", s1 in self);
const s2 = sz;
console.log(self[s2], self[s2] ?? "e", s2 in self, delete self[s1], self[s1]);
function f(r, k) {
    try {
        return r[k];
    } catch (e) {
        return e.message;
    }
}
console.log(f(p, "bad"), f(p, "n1"), f(self, "n1"), f(self, s1), f(self, "o"));
function w(r, k, v) {
    try {
        r[k] = v;
        return r[k];
    } catch (e) {
        return e.message;
    }
}
console.log(w(p, "bad", 1), w(p, "f", "g" + 1), w(self, "f", "g" + 1), w(self, s1, {
    b: 1
}), back.f);
self[self["n" + 1]] = 4;
console.log(self["n1"]);
console.log(self[self["o"].a[0]]);
