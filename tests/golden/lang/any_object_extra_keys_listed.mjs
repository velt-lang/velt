const src = ()=>({
        x: "a",
        d: 1,
        y: [
            1,
            2
        ]
    });
function keys() {
    const t = src();
    const own = {
        q: "s",
        d: 2
    };
    const r = src();
    const one = {
        d: 4
    };
    console.log(Object.keys(t), Object.keys(own), Object.keys(r), Object.keys(one));
    for (const x of [
        t,
        own
    ]){
        let o = "";
        for(const k in x){
            o += `${k} `;
        }
        console.log(o, Object.keys(x).length);
    }
}
function tests() {
    const t = src();
    const own = {
        q: "s",
        d: 2
    };
    const r = src();
    console.log("x" in t, "x" in own, "y" in r, "d" in t, "q" in t, "x" in src());
    for (const k of [
        "x",
        "z",
        "d",
        "toString"
    ]){
        console.log(k, k in t, k in own, k in r);
    }
    console.log(Object.hasOwn(t, "x"), Object.hasOwn(own, "x"), Object.hasOwn(t, "toString"));
    console.log(Object.prototype.hasOwnProperty.call(r, "y"));
}
function branch(v) {
    if (v === null) {
        return "null";
    }
    if ("x" in v) {
        return `x of ${Object.keys(v).join()}`;
    }
    return `none of ${Object.keys(v).join()}`;
}
function changed() {
    const t = src();
    const a = t;
    a.added = 1;
    console.log(Object.keys(t), "added" in t);
    delete a.x;
    console.log(Object.keys(t), "x" in t);
}
async function later(t) {
    let o = "";
    for(const k in t){
        o += k;
        await null;
    }
    return o;
}
const area = (s)=>"r" in s ? s.r * 3 : s.side * s.side;
keys();
tests();
console.log(branch(src()), branch({
    d: 1
}), branch(null));
changed();
console.log(await later(src()));
console.log(area({
    kind: "circle",
    r: 2
}), area({
    kind: "square",
    side: 3
}));
