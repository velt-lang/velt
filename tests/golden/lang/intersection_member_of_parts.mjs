// A member several parts of an intersection have, or the bound of its type parameter, has the
// intersection of their types, whatever their order; and an object made of a spread with the
// member set again is its part's type. Expected output: Node's.
function a(x) {
    return x.extra;
}
console.log(a({ a: 1, extra: "r" + 1 }));
function b(p) {
    return p.extra;
}
console.log(b({ extra: "gg" }));
function c(x) {
    return x.v;
}
console.log(c({ a: 1, v: "both" }));
function d(p) {
    return p.size;
}
console.log(d({ size: 4 }));
function e(x) {
    x.extra = "set";
}
const held = { a: 1, extra: "r" };
e(held);
console.log(held.extra);
function take(q) {
    return ("v" in q) + ":" + (q.v ?? "none");
}
function spread(p) {
    return take({ ...p, v: p.v });
}
console.log(spread({ v: "ab" + 1 }), spread({}), spread({ v: "q" }));
function bump(p) {
    p.w = 4;
    p.w += 1;
    return p.w;
}
const box = { w: 1 };
console.log(bump(box), box.w);
function width(p) {
    const { w = 9 } = p;
    return w;
}
console.log(width({ w: 2 }));
