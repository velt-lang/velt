// An element that was tested and then moved or replaced (`shift`, `reverse`, `xs[k] = v`) is read
// as it is, and checked only where the type the test left is needed (#6058).
const xs = ["b", "a"];
if (xs[0] !== null) {
    xs.reverse();
    console.log(xs[0].length, xs[0].toUpperCase());
    const i = 0;
    let k = 0;
    xs[k] = "zz";
    console.log(xs[0].length + 1);
    const v = xs[0];
    console.log(v.length);
    const n = xs[0];
    console.log(n);
}
const js = [
    { kind: "a", n: 1 },
    { kind: "a", n: 2 },
];
if (js[0].kind === "a") {
    js.reverse();
    console.log(js[0].n);
    const j = js[0];
    console.log(j.n, j);
    const o = { j: js[0] };
    console.log(o.j.kind);
    js.shift();
    console.log(js[0].n);
}
const us = ["x", "yy"];
if (typeof us[0] === "string") {
    us.reverse();
    console.log(us[0].length);
    const u = us[0];
    console.log(u.length, u);
    if (typeof us[0] === "string") {
        const w = us[0];
        console.log(w.toUpperCase());
    }
}
const ns = [3, null, 5];
if (ns[0] !== null) {
    ns.splice(0, 1);
    const m = ns[0];
    console.log(m ?? "none", ns[0] ?? 0, String(ns[0]), ns[0] === null);
    if (ns[0] === null) {
        ns.shift();
        const p = ns[0];
        console.log(p);
    }
}
class C {
    rows = ["a", null];
    go() {
        if (this.rows[0] !== null) {
            this.rows.shift();
            const r = this.rows[0];
            console.log(r, [this.rows[0]]);
        }
    }
}
new C().go();
const t = ["q", 1];
const rows = [t];
if (rows[0][0] !== null) {
    rows.unshift([null, 2]);
    const c = rows[0][0];
    console.log(c, rows[0]);
}
for (let r = 0; r < 2; r++) {
    const q = ["a", "b", null];
    if (q[0] !== null) {
        while (q.length > 1) {
            q.shift();
            const v = q[0];
            console.log(v);
        }
    }
}
const queue = ["a", "b", null];
while (queue[0] !== null) {
    queue.shift();
    const v = queue[0];
    console.log(v);
    console.log([queue[0]], { v: queue[0] });
}
const os = [{ f: "x" }, { f: null }];
if (os[0].f !== null) {
    os.shift();
    const v = os[0].f;
    console.log(v, os[0].f);
    let i = 0;
    os[i] = { f: "z" };
    console.log(os[0].f);
}
const mixed = ["a", 7];
if (typeof mixed[0] === "string") {
    mixed.reverse();
    const v = mixed[0];
    console.log(v, typeof mixed[0]);
    console.log(mixed[0]);
}
