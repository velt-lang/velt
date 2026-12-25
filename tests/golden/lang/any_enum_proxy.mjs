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
function live(raw) {
    return new Proxy(raw, {
        get (t, k) {
            return Reflect.get(t, k);
        },
        set (t, k, v) {
            console.log("set", String(k), v);
            t[k] = v;
            return true;
        }
    });
}
const raw = {
    m: 1,
    c: "blue",
    x: 5,
    n: 0,
    a: [
        0,
        1
    ],
    r: {
        k: "blue"
    },
    t: [
        1,
        "red"
    ]
};
const p = live(raw);
console.log(p.m === 1, p.c, p.x, p.o, p.n, p.a[1], p.r.k, p.t[0]);
p.m = 0;
p.c = "red";
p.x = 2;
p.o = 1;
p.n = null;
p.a = [
    1
];
p.r = {
    z: "red"
};
console.log(raw.m, raw.c, raw.x, raw.o, raw.n, raw.a, raw.r);
class K {
    m = 1;
    c = "red";
    get g() {
        return this.m;
    }
}
const k = live(new K());
console.log(k.m, k.c);
k.m = 0;
k.c = "blue";
console.log(k.m, k.c);
const { m, c } = p;
console.log(m, c);
p.m = 1;
console.log(p.m, raw.m);
switch(p.c){
    case "red":
        console.log("red");
        break;
    default:
        console.log("other");
}
