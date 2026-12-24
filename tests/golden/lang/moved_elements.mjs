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
// Moved in a way that isn't seen where the element is read: in the test, tested again after it, later
// in the loop, through another name or in a closure.
const a1 = ["a", null, "c"];
if (a1[0] !== null) {
    a1.shift();
    if (a1[0] !== null) {
        console.log("n");
    }
    const v = a1[0];
    console.log(v);
}
const a2 = ["a", null, "c"];
if (a2[0] !== null) {
    for (let i = 0; i < 3; i++) {
        const v = a2[0];
        console.log(v);
        a2.shift();
    }
}
const a3 = ["a", null, "c"];
const c3 = a3[0] !== null && a3.shift() !== undefined ? a3[0] : "no";
console.log(c3);
const a4 = ["a", null, "c"];
if (a4[0] !== null) {
    a4?.shift();
    const v = a4[0];
    console.log(v);
}
const a5 = ["a", null, "c"];
const ys = a5;
if (a5[0] !== null) {
    ys.shift();
    const v = a5[0];
    console.log(v);
}
const g = (xs) => {
    if (xs[0] !== null) {
        [1].forEach(() => {
            xs.shift();
        });
        const v = xs[0];
        console.log(v);
    }
};
g(["a", null]);
const mat = [["a", null], ["c"]];
if (mat[0][0] !== null) {
    const row = mat[0];
    row.shift();
    const v = mat[0][0];
    console.log(v);
}
function f6(xs) {
    if (xs[0] !== null) {
        const p = xs;
        p[0] = null;
        const v = xs[0];
        console.log(v);
        console.log(`${v}`);
    }
}
f6(["q"]);
function f7(js) {
    if (js[0].kind === "a") {
        const q = js;
        q.shift();
        const v = js[0];
        console.log(v, js[0]);
    }
}
f7([
    { kind: "a", n: 1 },
    { kind: "b", s: "x" },
]);
// A copy is what the test left where that is needed.
const line = ["ab", "c", null];
const out = [];
while (line.length > 0) {
    if (line[0] !== null) {
        const first = line[0];
        const item = { first, n: line[0].length };
        out.push({ v: item.first });
        console.log(item.first.length, [first].map((s) => s.toUpperCase()), first + "!", first.length);
        const k = first;
        console.log(k.length, k);
        const fn = () => first.length;
        console.log(fn());
        const { length } = first;
        console.log(length);
    }
    line.shift();
}
console.log(out);
function total(js) {
    let t = 0;
    while (js.length) {
        if (js[0].kind === "a") {
            const j = js[0];
            t += j.n;
            const o = { j };
            t += o.j.n;
            const { n } = j;
            t += n;
        }
        else {
            const j = js[0];
            console.log(j.s);
        }
        js.shift();
    }
    return t;
}
console.log(total([
    { kind: "a", n: 1 },
    { kind: "b", s: "x" },
    { kind: "a", n: 5 },
]));
function first(xs) {
    if (xs[0] !== null) {
        const x = xs[0];
        xs.shift();
        return x;
    }
    return "-";
}
console.log(first(["z"]), first([null]));
function inferred(xs) {
    if (xs[0] !== null) {
        const x = xs[0];
        xs.shift();
        return x;
    }
    return "-";
}
console.log(inferred(["zz"]).length);
const nums = [3, 4];
if (nums[0] !== null) {
    let c = nums[0];
    c += 1;
    nums.shift();
    console.log(c * 2, c);
    const m = nums[0];
    console.log(m);
}
const wide = (j) => {
    if (j !== null) {
        console.log(j.kind, j);
    }
};
const more = (j) => (typeof j === "string" ? j : j.kind);
function widen(js) {
    if (js[0].kind === "a") {
        js.shift();
        const v = js[0];
        wide(v);
        console.log(more(v));
        const w = v;
        console.log(w);
        const list = [v];
        console.log(list);
    }
}
widen([
    { kind: "a", n: 1 },
    { kind: "b", s: "x" },
]);
widen([
    { kind: "a", n: 1 },
    { kind: "a", n: 2 },
]);
function again(js) {
    if (js[0].kind === "a") {
        const v = js[0];
        wide(v);
        console.log(v.n, more(v));
        js.shift();
        wide(v);
        if (v.kind === "a") {
            wide(v);
            console.log(v.n);
        }
    }
}
again([
    { kind: "a", n: 1 },
    { kind: "b", s: "x" },
]);
