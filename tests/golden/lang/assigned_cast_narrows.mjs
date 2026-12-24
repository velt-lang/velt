class Shape {
    name = "shape";
}
class Square extends Shape {
    side = 2;
}
const api = {
    find: (k) => ({ n: k.length }),
    load: async (x) => x * 10,
    name: "abc",
};
function cached(cache, k) {
    let it = cache.get(k);
    if (!it) {
        it = api.find(k);
        cache.set(k, it);
    }
    it.n++;
    return cache.get(k).n;
}
const loads = new Map();
async function loaded(x) {
    let p = loads.get(x);
    if (p === undefined) {
        p = api.load(x);
        loads.set(x, p);
    }
    return (await p) + 1;
}
function size(given) {
    if (!given) {
        given = api.name;
    }
    return given.length;
}
function declared() {
    const it = api.find("de");
    return it.n;
}
function upper(v) {
    let t = 0;
    t = v;
    return t.toUpperCase();
}
function side(s) {
    let q = null;
    q = s;
    return q.side;
}
// Still tested for the other member's class.
function other(v) {
    const s = v;
    if (s instanceof Part) {
        return "item " + s.id;
    }
    return s.name;
}
class Part {
    id = 1;
}
class Holder {
    item = null;
    fill() {
        this.item = api.find("field");
        return this.item.n;
    }
}
// A member of an intersection's part.
function both(o) {
    o.item = api.find("both");
    return o.item.n + o.b;
}
function pick(v, given) {
    let r = given;
    if (r === undefined) {
        r = v;
    }
    return r;
}
// To a union: not null, and still any member.
function text(v) {
    let t = null;
    t = v;
    return typeof t === "string" ? t.toUpperCase() : t.toFixed(1);
}
function row(v) {
    let r = { kind: "a", x: 1 };
    r = v;
    return r.kind === "b" ? r.y.length : r.x;
}
// To a type with a `null`: only the `undefined` is ruled out.
function orNull(v) {
    let t;
    t = v;
    return t === null ? "null" : t.toUpperCase();
}
function fixed() {
    let t = 0;
    t = "const";
    return t.toUpperCase();
}
async function main() {
    const cache = new Map();
    console.log(cached(cache, "four"), cached(cache, "four"), cache.size);
    console.log(await loaded(2), await loaded(2), loads.size);
    console.log(size(), size("given"), declared(), upper("up"), side(new Square()));
    console.log(other(new Square()));
    console.log(new Holder().fill(), both({ item: null, b: 1 }), pick(3, undefined), pick("e", "z"));
    console.log(text("t"), text(2), row({ kind: "b", y: "row" }), row({ kind: "a", x: 9 }));
    console.log(orNull(null), orNull("n"), fixed());
}
main();
export {};
