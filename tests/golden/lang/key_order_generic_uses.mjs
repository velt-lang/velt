// Node twin of key_order_generic_uses.velt.
function pick(p, v) {
    return {
        ...p,
        v
    };
}
console.log(JSON.stringify(pick({
    s: "s",
    n: 1
}, 2)), JSON.stringify(pick({
    n: 1
}, "q")));
function upd(b, p) {
    return {
        ...b,
        ...p
    };
}
console.log(JSON.stringify(upd({
    s: "s",
    v: 1,
    n: 2
}, {
    n: 3
})), JSON.stringify(upd({
    v: 1,
    n: 2,
    s: "s"
}, {
    s: "t",
    n: 3
})));
const a1 = upd({
    s: "s",
    v: 1,
    n: 2
}, {
    n: 3
});
console.log(Object.keys(a1).join(), a1, JSON.stringify(a1));
function rest(o) {
    const { c, ...r } = o;
    return {
        ...r,
        d: c
    };
}
console.log(JSON.stringify(rest({
    c: 1,
    b: 2,
    a: 3
})), JSON.stringify(rest({
    a: "a",
    c: 1,
    b: "b"
})));
function maybe(o, t) {
    return {
        ...o,
        t
    };
}
console.log(JSON.stringify(maybe({
    w: 1
}, 2)), JSON.stringify(maybe(undefined, 2)));
function cond(o, t, f) {
    return {
        ...f ? {
            w: 5
        } : {},
        ...o,
        t
    };
}
console.log(JSON.stringify(cond({}, 2, true)), JSON.stringify(cond({
    w: 1
}, 2, false)));
function wide(w, t) {
    return {
        ...w,
        p1: t
    };
}
console.log(JSON.stringify(wide({
    q5: 1,
    p9: 2,
    p2: 3
}, 4)));
class Q {
    name() {
        return "q";
    }
}
function nm(t) {
    const o = {
        w: 1
    };
    return {
        ...o,
        t
    };
}
console.log(Object.keys(nm(new Q())).join());
function ok(m, d) {
    return m.type === "ok" ? {
        ...m,
        data: d
    } : m;
}
console.log(JSON.stringify(ok({
    at: 1,
    type: "ok"
}, 5)), JSON.stringify(ok({
    type: "ok"
}, "d")), JSON.stringify(ok({
    e: "x",
    type: "err"
}, "d")));
function red(s, k) {
    return {
        ...s,
        n: k
    };
}
let st = {
    m: 1
};
st = red(st, 2);
st = red(st, 3);
console.log(JSON.stringify(st), st);
const lst = [
    {
        w: 1
    },
    {
        w: 2
    }
].map((o)=>maybe(o, "s"));
console.log(JSON.stringify(lst), lst);
const m2 = new Map();
m2.set("a", maybe({
    w: 3
}, 1));
console.log(JSON.stringify(m2.get("a")));
const plain = {
    w: 1,
    t: 2
};
console.log(JSON.stringify(plain), JSON.stringify(maybe(plain, 3)));
function* pairs(xs) {
    let k = 0;
    for (const a of xs){
        yield {
            a,
            ...{
                i: k++
            }
        };
    }
}
for (const p of pairs([
    "x",
    "y"
])){
    console.log(JSON.stringify(p));
}
const tup = [
    maybe({
        w: 1
    }, 2),
    1
];
console.log(JSON.stringify(tup));
