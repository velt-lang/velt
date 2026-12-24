class Base {
    next;
}
class Sub extends Base {
    s = 2;
}
function size(o) {
    return (o && o.on && o.size) || 10;
}
console.log(size(null), size({}), size({ on: true, size: 4 }), size({ on: false, size: 4 }));
function show(v) {
    const s = (typeof v === "string" && v) || "none";
    const n = (typeof v === "number" && v) || 5;
    return s.toUpperCase() + (n + 1);
}
console.log(show("q"), show(4), show(true), show(0), show(""));
const o = size({}) > 5 ? { on: true, name: "z", inner: { size: 9 } } : undefined;
const name = (o && o.on && o.name) || "none";
const deep = (o && o.inner && o.inner.size) || -1;
const cls = (o && o.on && "active") || undefined;
const made = (o && o.on && { w: deep }) || null;
console.log(name.length, deep * 2, cls?.length, made?.w);
const lengths = ["a", null, "bcd"].map((e) => (e !== null && e !== "a" && e.length) || 0);
console.log(lengths);
const base = new Sub();
base.next = new Sub();
const next = (o && base.next && base.next);
console.log(next.s, next === base.next, (o && o.on && o.inner).size);
// A tested operand has the type it is declared with, also after an assignment.
const known = (lengths.length > 0 && base.next && base.next);
console.log(known.s);
export {};
