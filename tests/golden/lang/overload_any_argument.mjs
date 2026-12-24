// Node twin of overload_any_argument.velt: prints its .out.

function wrap(target) {
    return typeof target === "string" ? {
        value: target
    } : target;
}
const obj = {
    q: 1
};
const wrapped = wrap(obj);
console.log(wrapped.q);
function signal(target) {
    if (typeof target !== "object") {
        return {
            value: target
        };
    }
    return target;
}
const held = {
    q: 1
};
const sig = signal(held);
console.log(sig.q);
const five = 5;
console.log(signal(five).value);
class C {
    tag = "c";
    m(x) {
        return typeof x === "string" ? x + this.tag : x * 2;
    }
    static s(x) {
        return typeof x === "boolean" ? !x : x.length;
    }
}
const n = 4;
const t = "t";
const l = [
    "a",
    "b"
];
const b = true;
const c = new C();
console.log(c.m(n), c.m(t), C.s(l), C.s(b));
const r = c.m(n);
console.log(r + 1, typeof r);
function same(x, y = "!") {
    return `${x}${y}`;
}
const s = same(n);
console.log(s.length, same(t).toUpperCase(), same(n, "?"));
function one(x, y = 0) {
    return x + y;
}
console.log(one(t), one(t, 3));
function cb(x, f) {
    return f(x);
}
console.log(cb(n, (v)=>v + 1), cb("q", (v)=>v + "w"), cb(2, (v)=>v * 3));
function un(x) {
    return typeof x;
}
console.log(un(c.m(t)));
const typed = c.m(n);
console.log(typed.toFixed(1));
async function pr(x) {
    return x;
}
pr(n).then((v)=>console.log("p", v));
console.log(await pr(t));
async function rows(q) {
    return typeof q === "string" ? [
        {
            id: 1,
            tags: [
                q
            ]
        }
    ] : q;
}
const got = await rows(t);
console.log(got.map((r)=>r.tags.map((g)=>g + r.id)).join());
rows(t).then((rs)=>rs.filter((r)=>r.id > 0)).then((rs)=>console.log(rs.length));
function relay(v) {
    const s = c.m(v);
    return s;
}
console.log(relay(3), relay("z"));
class Box {
    v;
    constructor(v){
        this.v = v;
    }
}
function mk(x) {
    return Array.isArray(x) ? x : new Box(x);
}
console.log(mk(l).length, mk(t).v, mk(t) instanceof Box);
