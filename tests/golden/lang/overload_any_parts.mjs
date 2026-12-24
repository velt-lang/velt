// Node twin of overload_any_parts.velt: prints its .out.

function box(t) {
    return {
        v: t,
        xs: [
            t,
            t
        ],
        in: {
            k: t
        },
        f: (n)=>t
    };
}
const s = "str";
const n = 4;
let t = null;
t = box(s).v;
console.log(t.length);
const b = box(s);
t = b.v;
console.log(t.length);
t = box(s).xs[0];
console.log(t.length);
t = b.in.k;
console.log(t.length);
t = b.f(1);
console.log(t.length);
t = b.xs.slice(1)[0];
console.log(t.length);
t = b.xs.map((x)=>x + "!")[1];
console.log(t.length);
console.log([
    ...box(s).xs.entries()
].length, new Set(b.xs).size);
const [p, ...rest] = b.xs;
console.log(p, rest);
class C {
    box(t) {
        return {
            v: t,
            xs: [
                t
            ]
        };
    }
}
const c = new C();
t = c.box(s).v;
console.log(t.length);
async function rows(q) {
    return typeof q === "string" ? [
        q,
        "bc"
    ] : q;
}
const x = await rows(s);
t = x[1];
console.log(t.length);
const m = box(n);
console.log(m.v, m.v + 1, m.xs, m.in, m.in.k, m.f(2), m.xs.length, m.xs.map((q)=>q), m.v === 4, `${m.v}`);
const d = m.v;
console.log(d, typeof d, [
    d
]);
for (const q of m.xs){
    console.log(q);
}
m.xs.push("z");
console.log(m.xs.join("-"), m);
m.v = 9;
b.v = "w";
b.xs[0] = "u";
console.log(m.v, b.v, b.xs);
