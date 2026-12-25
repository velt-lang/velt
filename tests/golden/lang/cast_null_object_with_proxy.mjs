const target = {
    a: 1
};
const counted = new Proxy(target, {
    get (t, k) {
        return t[k];
    }
});
console.log(counted.a);
function show(s) {
    const c = s.value;
    if (!c) {
        return "loading";
    }
    return c.title;
}
const pending = {
    get state () {
        return "pending";
    },
    get value () {
        return null;
    }
};
const ready = {
    state: "ready",
    value: {
        title: "tom",
        n: 3
    }
};
console.log(show(pending), show(ready));
const cats = [
    null,
    {
        title: "felix",
        n: 1
    }
];
const none = cats[0];
const cat = cats[1];
const e = none;
const f = cat;
console.log(e === null, e === undefined, e == null, typeof e, e, `${e}`, e ?? "none", !e);
console.log(f === null, f === undefined, f == null, typeof f, f?.n, f === cat, !f);
let g = cat;
g = none;
console.log(g, !g);
g = {
    title: "zoe",
    n: 2
};
console.log(g.title);
console.log(none === null, none?.title);
console.log(cat === null, cat?.title);
function result(x) {
    return x;
}
function fromAny(x) {
    return x;
}
function given(x) {
    return x ? x.title : "none";
}
const a = result(none);
const b = fromAny(null);
console.log(a ? 1 : 2, a?.title, a == null, b ? 1 : 2, b?.title, b ?? "none");
console.log(result(cat)?.title, fromAny(cat)?.title);
console.log(given(none), given(cat));
const held = {
    cat: none
};
const list = [
    none,
    cat
];
console.log(held.cat ? 1 : 2, list[0] ? 1 : 2, list[1]?.title);
function back(x) {
    const c = x;
    return c ? c.title : "none";
}
const missing = undefined;
console.log(back(undefined), back({
    title: "ann",
    n: 1
}), missing ? 1 : 2);
const field = {
    value: undefined
};
const holder = field;
console.log(holder.value ? 1 : 2, holder.value == null);
function cases(from) {
    const x = from;
    const out = [];
    switch(typeof x){
        case "object":
            out.push("object");
            break;
        default:
            out.push("other");
    }
    switch(x){
        case undefined:
            out.push("undefined");
            break;
        default:
            out.push("a value");
    }
    switch(typeof from){
        case "undefined":
            out.push("undefined");
            break;
        default:
            out.push("not undefined");
    }
    switch(from){
        case undefined:
            out.push("undefined");
            break;
        default:
            out.push("a value");
    }
    return out.join(", ");
}
console.log(cases(none));
console.log(cases(cat));
function tag(v) {
    const x = v;
    switch(typeof x){
        case "object":
            return "object";
        case "undefined":
            return "undefined";
    }
    return "other";
}
console.log(tag(null), tag(undefined), tag(cat));
class Walker {
    walk() {
        return "walks";
    }
}
const walks = [
    null,
    new Walker()
];
for (const w of walks){
    const x = w;
    console.log(x instanceof Walker, x?.walk(), x === null);
}
const both = new Map([
    [
        "none",
        null
    ]
]);
for (const key of [
    "none",
    "missing"
]){
    const x = both.get(key);
    console.log(x === null, x === undefined, x?.title);
}
