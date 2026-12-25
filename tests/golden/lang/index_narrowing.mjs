const mk = (n) => (n % 2 === 0 ? { kind: "file", size: n } : { kind: "dir", items: ["i" + n] });
function first(xs) {
    const e = xs[0];
    if (e.kind === "file") {
        return "f" + e.size;
    }
    if (xs[0].kind === "dir") {
        return "d" + xs[0].items.length;
    }
    return "?";
}
console.log(first([mk(2)]), first([mk(3)]));
function sw(xs) {
    switch (xs[0].kind) {
        case "file":
            return "s" + String(xs[0].kind);
        case "dir":
            return "t";
    }
}
console.log(sw([mk(2)]), sw([mk(3)]));
let es = [mk(4), mk(5)];
if (es[0].kind === "file" && es[1].kind === "dir") {
    console.log(es[0].size + es[1].items.length);
    es[0] = mk(6);
    console.log(es[0].kind);
    es = [mk(7)];
    console.log(es[0].kind);
}
const ns = ["a", null, "c"];
if (ns[0] !== null && ns[2]) {
    console.log(ns[0].length, ns[2].toUpperCase());
    ns[0] = null;
    console.log(ns[0], `${ns[0]}`);
}
if (ns[2] !== null) {
    ns.pop();
    ns.push(null);
    console.log(String(ns[2]), ns[2] === null);
}
const m = [["x"], []];
if (m[0][0] !== undefined) {
    console.log(m[0][0].length);
}
const t = ["q", mk(8), 4];
if (t[0] !== null && t[1].kind === "file" && typeof t[2] === "number") {
    console.log(t[0].length, t[1].size, t[2].toFixed(1));
}
function tup(p) {
    if (p !== null && p[1] !== null) {
        return p[1] + p[0].length;
    }
    return 0;
}
console.log(tup(["a", 4]), tup(["a", null]), tup(null));
class Q {
    list = [mk(2)];
    names = ["z"];
    clr() {
        this.names[0] = undefined;
    }
    go() {
        if (this.list[0].kind === "file") {
            const n = this.list[0].size;
            if (this.names[0]) {
                const l = this.names[0].length;
                this.clr();
                return `${n} ${l} ${this.names[0]} ${typeof this.names[0]}`;
            }
        }
        return "no";
    }
}
console.log(new Q().go());
for (let i = 0; i < 2; i++) {
    if (es[0].kind === "dir") {
        console.log(i, es[0].items[0]);
        es[0] = mk(10);
    }
    else if (es[0].kind === "file") {
        console.log(es[0].size);
    }
}
const o = { e: mk(2), r: { a: mk(3), b: mk(4) } };
if (o.e.kind === "file") {
    console.log(o.e.size, o.e.kind);
}
if (o.r["a"].kind === "dir") {
    console.log(o.r["a"].items);
}
if (o.r.b.kind === "file") {
    console.log(o.r.b.size);
}
const args = "k v".split(" ");
if (args[0] && args[1]) {
    console.log(args[0].length + args[1].length);
}
const f5 = { kind: "file", size: 4 };
const o5 = { e: f5, u: "a", n: { e: f5 } };
if (o5.e.kind === "file") {
    console.log(o5.e.size);
}
if (o5.n.e.kind === "file") {
    console.log(o5.n.e.size);
}
if (typeof o5.u === "string") {
    console.log(o5.u.toUpperCase());
}
const r5 = { a: f5 };
if (r5["a"].kind === "file") {
    console.log(r5["a"].size);
}
const k5 = "a";
if (r5[k5].kind === "file") {
    console.log(r5[k5].size);
}
const xs5 = ["a", null];
if (xs5[0] !== null) {
    console.log(xs5[0].length);
}
if (xs5[0]) {
    console.log(xs5[0].length);
}
const t5 = ["q", f5];
if (t5[0] !== null) {
    console.log(t5[0].length);
}
if (t5[1].kind === "file") {
    console.log(t5[1].size);
}
const both = () => [
    { kind: "a", n: 1 },
    { kind: "b", s: "x" },
];
const show = (s) => console.log(s.kind);
const as1 = both();
while (as1[0].kind === "a") {
    as1.shift();
    show(as1[0]);
}
const as2 = both();
if (as2[0].kind === "a") {
    as2.reverse();
    console.log(as2[0], as2[0].kind);
    const any = as2[0];
    console.log(any);
}
const held = { x: both()[0] };
const replace = () => {
    held.x = both()[1];
};
if (held.x.kind === "a") {
    console.log(held.x.n);
    replace();
    console.log(held.x.kind);
    show(held.x);
}
const as3 = both();
if (as3[0].kind === "a") {
    const first = as3[0];
    as3[0].n++;
    console.log(first.n, as3[0].n);
}
