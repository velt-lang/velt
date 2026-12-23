// Node twin of key_order_converted_places.velt.
function mkL(k) {
    return k === 0 ? {
        n: 0,
        s: "y"
    } : {
        s: "x",
        n: 1
    };
}
for (const k of [
    0,
    1
]){
    const m = mkL(k);
    console.log("opt", JSON.stringify(m), Object.keys(m).join());
}
class Holder {
    l;
    constructor(l){
        this.l = l;
    }
}
for (const k of [
    0,
    1
]){
    console.log("ctor", JSON.stringify(new Holder(mkL(k)).l));
}
function arg(m) {
    return JSON.stringify(m);
}
for (const k of [
    0,
    1
]){
    console.log("arg", arg(mkL(k)), arg({
        ...mkL(k),
        more: false
    }));
}
const arr = [
    mkL(0),
    mkL(1),
    {
        more: true,
        s: "q"
    },
    {
        s: "r",
        n: 1
    }
];
console.log("arr", JSON.stringify(arr));
async function pa(k) {
    await null;
    return mkL(k);
}
console.log("async", JSON.stringify(await pa(0)), JSON.stringify(await pa(1)));
function mb(v, f) {
    return f ? {
        t: 1,
        v
    } : {
        v,
        t: 2
    };
}
class C1 {
    hi() {
        return "c";
    }
}
const w3 = mb(new C1(), true);
const w4 = mb(new C1(), false);
console.log("widen", Object.keys(w3).join(), Object.keys(w4).join());
function mu(k) {
    return k > 0 ? {
        k: "l",
        ...mkL(k)
    } : {
        ...mkL(k),
        k: "l"
    };
}
console.log("union", JSON.stringify(mu(0)), JSON.stringify(mu(1)));
const nul = 1 > 0 ? mkL(1) : null;
console.log("null", JSON.stringify(nul));
const g = (t, k)=>({
        t,
        l: mkL(k)
    });
console.log("gen", JSON.stringify(g(1, 1)), JSON.stringify(g("a", 0)));
function mr(f) {
    return f ? {
        b: "b",
        a: 1
    } : {
        a: 1,
        b: "b"
    };
}
for (const f of [
    true,
    false
]){
    const o = mr(f);
    console.log("req", JSON.stringify(o), Object.keys(o).join(), o);
}
for (const f of [
    true,
    false
]){
    const o = {
        ...mr(f),
        a: 3
    };
    console.log("req2", JSON.stringify(o));
}
