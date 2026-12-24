const mk = () => [
    { kind: "a", n: 1 },
    { kind: "b", s: "x" },
];
function id(x) {
    return x;
}
const show = (s) => console.log(s.kind);
let z = mk();
if (z[0].kind === "a") {
    z.reverse();
    console.log(JSON.stringify(z[0]));
}
z = mk();
if (z[0].kind === "a") {
    z.reverse();
    const w = z[0];
    console.log(w);
}
z = mk();
if (z[0].kind === "a") {
    z.reverse();
    const w = [z[0]];
    console.log(w);
}
z = mk();
if (z[0].kind === "a") {
    z.reverse();
    const { kind } = z[0];
    console.log(kind);
}
z = mk();
if (z[0].kind === "a") {
    z.reverse();
    console.log(id(z[0]));
    const p = z[0];
    console.log(p);
    show(z[0]);
}
const z1 = mk();
if (z1[0].kind === "a") {
    z1.reverse();
    console.log(JSON.stringify(z1[0]));
    const w = z1[0];
    console.log(w);
    const v = [z1[0]];
    console.log(v);
    console.log(id(z1[0]));
    const p = z1[0];
    console.log(p, { p: z1[0] });
    show(z1[0]);
}
const o = { x: mk()[0] };
const f = () => {
    o.x = mk()[1];
};
if (o.x.kind === "a") {
    console.log(o.x.n);
    f();
    const w = o.x;
    console.log(w, o.x.kind);
    show(o.x);
}
const z2 = [
    { kind: "b", s: "y" },
    { kind: "a", n: 4 },
];
while (z2[0].kind === "b") {
    z2.shift();
    const next = z2[0];
    console.log(next);
    break;
}
const k = mk();
if (k[0].kind === "a") {
    const w = k[0];
    console.log(w.n, k[0].n);
    k[0].n++;
    console.log(w.n);
    const only = (a) => a.n;
    console.log(only(k[0]), only(w));
}
const plain = mk();
if (plain[0].kind === "a") {
    const w = plain[0];
    console.log(w.n);
    const it = { w: plain[0] };
    console.log(it.w.n, [plain[0]].map((a) => a.n));
}
class C {
    hi() {
        return "C";
    }
    c = 1;
}
class D {
    hi() {
        return "D";
    }
    d = 2;
}
const cs = [new C(), new D()];
if (cs[0] instanceof C) {
    console.log(cs[0].c);
    cs.reverse();
    console.log(cs[0].hi());
}
