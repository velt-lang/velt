const queue = [
    { kind: "a", n: 1 },
    { kind: "a", n: 2 },
    { kind: "b", s: "x" },
];
while (queue[0].kind === "a") {
    queue.shift();
    console.log(queue[0].kind);
}
const es = [
    { kind: "a", n: 1 },
    { kind: "b", s: "x" },
];
if (es[0].kind === "a") {
    es.shift();
    const { kind } = es[0];
    console.log(kind);
}
const mk = () => [
    { kind: "a", n: 1, v: 1 },
    { kind: "b", s: "x", v: "y" },
    { kind: "c", v: "z" },
];
function drop(q) {
    q.shift();
}
function show(s) {
    return "<" + s + ">";
}
const q = mk();
if (q[0].kind === "a") {
    drop(q);
    console.log(q[0].kind, `${q[0].kind}`, "k" + q[0].kind, show(q[0].kind), q[0].v);
}
const r = mk();
if (r[0].kind === "a") {
    const i = 0;
    r[i] = { kind: "c", v: "w" };
    const { kind } = r[0];
    console.log(kind);
    const k = r[0].kind;
    console.log(k, k.length);
}
const w = mk();
if (w[0].kind !== "c") {
    w.reverse();
    const k = w[0].kind;
    console.log(k, w[0].kind.length, w[0].kind.toUpperCase());
}
const u = mk();
if (u[0].kind === "a") {
    const n = u[0].v;
    const kk = u[0].kind;
    console.log(n, kk, u[0].v.toFixed(1), u[0].n);
    const { v, n: m } = u[0];
    console.log(v, m);
    const { kind, ...rest } = u[0];
    console.log(kind, rest);
}
class Box {
    x = { kind: "a", n: 1, v: 1 };
    swap() {
        this.x = { kind: "b", s: "x", v: "y" };
    }
}
const b = new Box();
if (b.x.kind === "a") {
    b.swap();
    console.log(b.x.kind, `${b.x.kind}`, b.x.v);
}
const rec = { p: { kind: "a", n: 1, v: 1 } };
for (const k in rec) {
    if (rec[k].kind === "a") {
        rec[k] = { kind: "c", v: "z" };
    }
    console.log(rec[k].kind);
}
const tup = [{ kind: "a", n: 1, v: 1 }, 2];
const setT = () => {
    tup[0] = { kind: "c", v: "t" };
};
if (tup[0].kind === "a") {
    setT();
    console.log(tup[0].kind, tup[0].kind === "a" ? "still" : "no");
}
switch (q[0].kind) {
    case "b":
        drop(q);
        console.log(q[0].kind);
}
async function later() {
    const a = mk();
    if (a[0].kind === "a") {
        await Promise.resolve();
        a.shift();
        console.log(a[0].kind, JSON.stringify({ k: a[0].kind }), [a[0].kind]);
    }
}
later();
class P {
    t = "p";
    id = 1;
    only = 3;
}
class R {
    t = "q";
    id = 2;
}
const xs = [new P(), new R()];
if (xs[0] instanceof P) {
    console.log(xs[0].only);
    xs.shift();
    console.log(xs[0].t, xs[0].id);
    const { id } = xs[0];
    console.log(id);
}
const ys = [
    { kind: "s", f: () => 1 },
    { kind: "t", f: () => 2 },
];
if (ys[0].kind === "s") {
    ys.shift();
    console.log(ys[0].kind);
}
const zs = [
    { ok: true, v: 1 },
    { ok: false, e: "bad" },
];
while (zs.length > 0 && zs[0].ok) {
    zs.shift();
    console.log(zs[0].ok);
}
