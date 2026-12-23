var Mode = /*#__PURE__*/ function(Mode) {
    Mode[Mode["A"] = 0] = "A";
    Mode[Mode["B"] = 1] = "B";
    Mode[Mode["C"] = 7] = "C";
    return Mode;
}(Mode || {});
var Col = /*#__PURE__*/ function(Col) {
    Col["Red"] = "red";
    Col["Blue"] = "blue";
    return Col;
}(Col || {});
function mk() {
    return {
        m: 1,
        c: "blue",
        u: "s",
        w: "red",
        l: [
            0,
            7
        ],
        nest: {
            m: 7
        }
    };
}
const v = mk();
console.log(v.m === 1, v.c === "blue", v.u, v.w === "red", v.l[1] === 7, v.nest.m, v);
const a = v;
a.u = 7;
console.log(v.u === 7, v.u);
a.u = "z";
console.log(v.u);
a.w = 5;
console.log(v.w);
a.w = "blue";
console.log(v.w === "blue");
a.w = null;
console.log(v.w);
const i = {
    m: 0,
    u: 7,
    w: "red",
    l: [],
    mp: new Map([
        [
            1,
            "red"
        ]
    ]),
    st: new Set([
        "blue"
    ]),
    f: (m)=>m === 7 ? "blue" : "red",
    nest: {
        m: 1
    }
};
const x = i;
console.log(x.mp.get(1), x.st.has("blue"), x.f(7), x.f(0), x.nest.m, x.u, x.w);
x.nest.m = 7;
x.l.push(7);
x.mp.set(7, "blue");
x.st.add("red");
console.log(i.nest.m === 7, i.l, i.mp.get(7), i.st.size, [
    ...i.st
]);
function id(t) {
    return t;
}
console.log(id(7), id("blue"), id([
    0,
    7
]), id({
    q: "red"
}), typeof id(0));
function field(t, k) {
    return t[k];
}
console.log(field(i, "m"), field({
    c: "red"
}, "c"), field({
    c: "red"
}, "c"));
async function later(o) {
    await Promise.resolve();
    return o.m;
}
console.log(await later(i));
function* gen() {
    yield 0;
    yield 7;
}
for (const q of gen()){
    const qa = q;
    console.log(qa);
}
console.log("m" in x, delete x.c, Object.entries(x.nest), structuredClone(i.nest), {
    ...x.nest
});
class Base {
    v;
    constructor(v){
        this.v = v;
    }
    get g() {
        return this.v;
    }
    set g(n) {
        this.v = n;
    }
    swap(n) {
        const o = this.v;
        this.v = n;
        return o;
    }
    static make(m) {
        return m;
    }
}
const b = new Base(7);
console.log(b.v, b.g, b.swap(1), b.v);
b.g = 0;
console.log(b.v);
const bc = new Base(undefined);
console.log(bc.v);
bc.v = "red";
console.log(bc.g);
const [d0, d1] = [
    0,
    "red"
];
console.log(d0, d1);
const { m: mm = 9, zz = 8 } = i;
console.log(mm, zz);
