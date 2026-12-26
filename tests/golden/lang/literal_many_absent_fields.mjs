// check: no leaks
// Objects that leave most fields of their type absent, as the elements of an array of many shapes do:
// what is there, what is not, and what a throw half way drops.
let n = 0;
let at = 0;
function t(s) {
    n++;
    if (n === at) {
        throw new Error("@" + s);
    }
    return s;
}
class R {
    n;
    constructor(n) {
        this.n = n;
    }
}
// The keys sorted: the objects of one array share an order of their keys.
function text(o) {
    return Object.entries(o)
        .sort((a, b) => (a[0] < b[0] ? -1 : 1))
        .map((e) => e[0] + (e[1] === undefined ? "u" : JSON.stringify(e[1])))
        .join();
}
function make() {
    let moved = [t("m")];
    const shared = { z: "z" };
    const l = [
        { k0: t("k0"), id: 0 },
        { k1: [t("k1")], id: 1 },
        { k2: { a: t("k2"), b: { c: 1 } }, id: 2 },
        { k3: true, id: 3 },
        { k4: null, id: 4 },
        { k5: undefined, id: 5 },
        { k6: new R(t("k6")), id: 6 },
        { k7: () => "f" + shared.z, id: 7 },
        { k8: 1.5, id: 8 },
        { k9: 9, id: 9 },
        { k10: moved, id: 10 },
        { k11: new Map([["a", 1]]), id: 11 },
        { k12: shared, id: 12 },
        { k13: "", id: 13 },
        { k14: 0, id: 14 },
        { k15: false, id: 15 },
        { k16: [[1], [2]], id: 16 },
        { k17: t("k17") + "x", k18: 18, id: 17 },
        { id: 18, k19: ["a", 1] },
        { k20: new Set([1]), id: 19 },
        { id: 20, k21: null },
        { k22: "last" },
        { k0: "again", k22: t("k22"), id: 22 },
        { id: 23, k3: false, k1: [] },
        {},
    ];
    moved = [];
    shared.z = "Z";
    l[0].k0 = "set";
    l[1].k5 = undefined;
    l[3].k9 = 7;
    delete l[2].k2;
    l[4].k13 = "new";
    const out = [];
    for (const o of l) {
        out.push(Object.keys(o).sort().join(), "k5" in o, o.k7?.(), o.k9 === undefined ? "-" : String(o.k9), o.k6?.n, o.k10?.length, o.k21 === undefined, o.k4 === null, o.k19?.[1], o.k11?.get("a"), text({ ...o, k9: 0, k7: 0 }));
    }
    const c = l.map((o) => ({ ...o, extra: 1 }));
    c[0].k0 = "copy";
    out.push(l[0].k0, c.length, c[5].extra, Object.keys(c[17]).sort().join());
    const [a, , b] = l;
    out.push(a.id, b.k2, l.filter((o) => o.k22).length, l.find((o) => o.k17)?.k18);
    return out;
}
for (let i = 0; i < 20; i++) {
    at = i;
    n = 0;
    let r = "";
    try {
        r = make().map(String).join("|");
    }
    catch (e) {
        r = e.message;
    }
    console.log(i, r);
    if (i > n) {
        break;
    }
}
const o = [
    { t: 1 },
    { r: { b: "in", t: 3 }, t: 2 },
    { a: 0, d: false, t: 4 },
    { s: undefined, t: 5 },
    { s: { x: 1 }, t: 6 },
];
for (const x of o) {
    console.log(JSON.stringify(x), Object.keys(x).join(), "a" in x, "s" in x, x.s, x.r?.b, Object.entries(x).length, x);
}
const seen = {};
seen.a = 5;
seen.q = "q";
console.log(seen, { ...seen, ...o[2] }.t);
