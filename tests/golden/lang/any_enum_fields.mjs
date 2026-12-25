var Mode = /*#__PURE__*/ function(Mode) {
    Mode[Mode["A"] = 0] = "A";
    Mode[Mode["B"] = 1] = "B";
    return Mode;
}(Mode || {});
var Col = /*#__PURE__*/ function(Col) {
    Col["Red"] = "red";
    Col["Blue"] = "blue";
    return Col;
}(Col || {});
var Mix = /*#__PURE__*/ function(Mix) {
    Mix[Mix["N"] = 2] = "N";
    Mix[Mix["S"] = 5] = "S";
    return Mix;
}(Mix || {});
const i = {
    m: 1,
    c: "blue",
    x: 5,
    n: 0,
    u: "red",
    a: [
        0,
        1
    ],
    t: [
        1,
        "red"
    ],
    r: {
        k: "blue"
    }
};
const x = i;
for (const k of [
    "m",
    "c",
    "x",
    "o",
    "n",
    "u"
]){
    console.log(k, x[k], typeof x[k]);
}
console.log(x.a[1], x.t[0], x.t[1], x.r.k);
console.log(JSON.stringify(x), x);
console.log(Object.values(x).length, x.m === 1, x.c === "blue");
x.m = 0;
x.c = "red";
x.n = null;
x.x = 5;
x.o = 1;
console.log(i.m === 0, i.c, i.n, i.x, i.o);
x.a[0] = 1;
x.t[1] = "blue";
x.r.z = "red";
console.log(i.a, i.t, i.r);
class K {
    m = 1;
    c = "red";
    get g() {
        return this.m;
    }
    set s(v) {
        this.c = v;
    }
    f(m) {
        return m === 0 ? "red" : "blue";
    }
}
const kk = new K();
const y = kk;
console.log(y.m, y.c, y.g, y.f(1));
y.s = "blue";
console.log(kk.c);
console.log({
    ...x
}.m, Object.entries(y));
