const mk = () => [
    { kind: "a", n: 1, id: 1 },
    { kind: "b", s: "x", id: 2 },
];
const z1 = mk();
if (z1[0].kind === "a") {
    z1.reverse();
    const w = z1[0];
    console.log(w.kind, w.id, `${w.kind}:${w.id}`);
    const { id } = w;
    console.log(id);
    const f = () => w.id;
    console.log(f());
    const v = w;
    console.log(v.id, v);
    const k = w.kind;
    console.log(k);
}
const z2 = mk();
if (z2[0].kind === "a") {
    z2.reverse();
    const w = z2[0];
    w.id = 7;
    console.log(w.id, z2[0].id);
    console.log(w);
}
const z3 = mk();
if (z3[0].kind === "a") {
    z3.reverse();
    let w = z3[0];
    console.log(w.id, w.kind);
    const [q] = [z3[0]];
    console.log(q.id);
}
const z4 = mk();
if (z4[0].kind === "a") {
    z4.reverse();
    const { kind } = z4[0];
    console.log(kind);
    const p = z4[0];
    console.log(p.id, z4[0].id, z4[0].kind);
    const { id: i2, kind: k2 } = z4[0];
    console.log(i2, k2);
}
const o = { x: mk()[0] };
const set = () => {
    o.x = mk()[1];
};
if (o.x.kind === "a") {
    set();
    const w = o.x;
    console.log(w.kind, w.id);
    const { id } = w;
    console.log(id);
    w.id = 8;
    console.log(o.x.id, (() => w.id)());
}
const q = mk();
while (q.length > 0 && q[0].kind === "a") {
    q.shift();
    const next = q[0];
    console.log(next.kind, next.id);
}
const keep = mk();
if (keep[0].kind === "a") {
    const w = keep[0];
    console.log(w.n, w.id, w.kind, (() => w.n)());
    const { n, id } = w;
    console.log(n, id);
    w.n = 3;
    w.id = 4;
    w.id++;
    w.id += 2;
    keep[0].id++;
    console.log(keep[0].n, w);
    const v = w;
    console.log(v.n);
    const only = (a) => a.n;
    console.log(only(v));
}
