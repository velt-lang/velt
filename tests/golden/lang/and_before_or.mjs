const p = { x: 1 };
const n = [1].length;
const s = n > 0 ? "k" : "";
const a = (n > 0 && p) || undefined;
const b = (n > 5 && p) || null;
const c = (s && p) || undefined;
console.log(a === p, b, c === p, ((n > 0 && p) || undefined) === p);
const d = (n > 5 && p) || { x: 9 };
const e = (n > 0 && n < 2 && p) || undefined;
const f = (n > 0 && [1, 2]) || [];
const g = (n && "x") || "yy";
console.log(d.x, e?.x, f.length, g.length);
function label(o) {
    return (o.on && o.text) || "none";
}
console.log(label({ on: true, text: "z" }), label({ on: false, text: "z" }), label({ on: true }));
// An `x` that may be `true` itself stays.
const h = (n > 0 && (n > 0 ? "v" : true)) || undefined;
const i = (n > 0 && n > 5) || undefined;
console.log(h, i);
// Left sides of different types, and a `null` where no type is written.
const j = (n > 0 && s && n && p) || undefined;
const k = (n > 0 && p) || null;
const l = (n > 5 ? "a" : "") || null;
console.log(j === p, k?.x, l, (n > 0 && s && { x: 7 }).x);
export {};
