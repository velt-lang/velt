const a = { x: undefined };
console.log(a.x, "x" in a);
const b = {};
const b2 = { x: { p: 1, q: 2 } };
console.log(b.x, b2.x?.p, b2.x?.q);
const c = { x: undefined };
console.log(c.x, c);
const e = { x: "s" };
const s = e.x;
console.log(s);
const d = { x: null };
console.log(d.x, d);
function read(props, d) {
    return props.extra ?? d;
}
const o = { n: 1 };
const u = { n: 1, extra: undefined };
const s1 = read(o, "d");
const t = read(u, "e");
console.log(s1, t);
