// Node twin of key_order_generic_forms.velt.
function put(p, v) {
    const q = {
        ...p
    };
    q.v = v;
    return q;
}
console.log(put({
    n: 1
}, 2), put({
    z: "z",
    n: 1
}, "s"));
function ent(p) {
    return Object.keys(p).join();
}
console.log(ent({
    z: "a",
    n: 1
}), ent({
    n: 1,
    v: "x"
}));
class Reg {
    m = [];
    add(at, k, v) {
        const base = {
            at
        };
        this.m.push({
            ...base,
            v,
            k
        });
        return this;
    }
    show() {
        return JSON.stringify(this.m);
    }
}
console.log(new Reg().add(1, "a", 2).show(), new Reg().add(1, 7, 2).show());
function opt(t, f) {
    const r = {
        b: 1,
        a: 2
    };
    if (f) {
        r.t = t;
    }
    return r;
}
console.log(opt(1, true), opt("s", false), opt({
    q: 1
}, true));
function del(o, t) {
    delete o.t;
    o.t = t;
    return JSON.stringify(o);
}
console.log(del({
    t: 1,
    w: 2
}, 3), del({
    w: 2
}, "x"));
const h = {
    a: 1,
    b: 2
};
function gext(o) {
    const c = {
        ...o
    };
    return {
        o: c,
        keys: JSON.stringify(c)
    };
}
console.log(gext({
    b: 1,
    a: 2
}).keys, JSON.stringify(gext(h).o), gext({
    b: 3
}).keys);
async function agen(xs) {
    let s = {
        n: 0
    };
    for (const x of xs){
        await null;
        s = {
            ...s,
            last: x
        };
    }
    return JSON.stringify(s);
}
console.log(await agen([
    1,
    2
]), await agen([
    "a"
]));
function outer(t) {
    const inner = (u)=>({
            u,
            ...{
                w: 1,
                t
            }
        });
    return inner;
}
console.log(outer(1)("x"), outer("a")(true), JSON.stringify(outer(1)(2)));
function ins(t, x, left) {
    return left ? {
        ...t,
        l: x
    } : {
        ...t,
        r: x
    };
}
console.log(JSON.stringify(ins(ins({
    v: 1
}, {
    v: 2
}, false), {
    v: 3
}, true)));
function wrap(r) {
    return {
        ok: true,
        ...r,
        id: 9
    };
}
console.log(JSON.stringify(wrap({
    tag: "x",
    id: 1
})), JSON.stringify(wrap({
    extra: 1,
    id: 1
})));
class Cn {
    a;
    b = 1;
    constructor(a){
        if (a !== undefined) {
            this.a = a;
        }
    }
}
function cs(c, a) {
    return {
        z: 0,
        ...c,
        a
    };
}
console.log(JSON.stringify(cs(new Cn(), 5)), JSON.stringify(cs(new Cn("p"), "q")));
let ev = "";
function e1(t) {
    ev += String(t);
    return t;
}
function eo(o, x, y) {
    return {
        ...o,
        w: e1(x),
        t: e1(y)
    };
}
console.log(eo({
    w: 0
}, 1, 2), eo({}, 3, 4), ev);
