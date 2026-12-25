// The arrays of array_differing_objects.velt where an `any`, `unknown` or a written type is expected,
// and what is done with them: printed, serialized, destructured, sorted, assigned and copied.
function send(status, body) {
    return status + JSON.stringify(body);
}
console.log(send(200, { errors: [{ field: "a", msg: "m" }, { field: "b" }] }));
console.log(send(200, [{ id: 1 }, { id: 2, name: "x" }]));
const v = [{ n: 1 }, { n: "x", b: 2 }];
console.log(v[0].n, v[1].b, v[0].b, JSON.stringify(v));
console.log(JSON.stringify({ items: [{ n: 1 }, { n: 2, b: 2 }] }));
const xs = [{ n: 1 }, { n: 2, b: 2 }];
console.log(xs[0].b, xs[1].b, xs.length, xs);
const r = { list: [{ a: 1 }, { b: "s" }] };
console.log(JSON.stringify(r), r);
const o = [{ b: 1, a: 2 }, { a: 3, b: 4, c: 5 }, { c: 6 }];
console.log(JSON.stringify(o), Object.keys(o[2]).join(), "a" in o[2], "c" in o[1]);
for (const x of xs) {
    if (x.b !== undefined) {
        console.log(x.b + 1);
    }
}
const typed = [{ id: 1 }, { id: 2, name: "n" }];
console.log(typed);
const xs2 = [{ id: 1 }, { id: 2, name: "x" }];
const ys = xs2;
ys[0].name = "set";
console.log(xs2[0].name, xs2);
const a1 = [{ n: 1 }, { m: 2 }];
console.log(a1, a1.length);
a1.push(3);
console.log(JSON.stringify(a1));
const un = [{ n: 1 }, { n: 2, b: { c: [1, "x"] } }];
console.log(un, JSON.stringify(un));
console.log([{ a: 1 }, { b: 2 }].map((o) => o.a ?? o.b).join(), [{ a: 1, b: 2 }, { a: 3 }].reduce((s, o) => s + o.a + (o.b ?? 0), 0));
for (const { id, name = "none" } of [{ id: 1 }, { id: 2, name: "two" }]) {
    console.log(id, name);
}
const cfg = {
    routes: [
        { path: "/", exact: true },
        { path: "/a", children: [{ path: "b" }, { path: "c", lazy: true }] },
    ],
};
console.log(JSON.stringify(cfg, null, 1), cfg.routes[1].children.length, cfg.routes[0].children, cfg.routes[1].children?.[1].lazy);
const e2 = [{ a: 1 }, { a: 2, f: (x) => x + 1 }];
console.log(e2[1].f(2), e2[0].f?.(1));
const keys = [{ a: 1 }, { "b-c": 2, 5: "five" }];
console.log(JSON.stringify(keys), Object.keys(keys[1]).join("|"));
const same = [
    { a: 1, b: "x" },
    { b: "y", a: 2 },
];
console.log(JSON.stringify(same), same);
const sorted = [{ n: "b", v: 2 }, { n: "a" }, { n: "c", v: 1, w: true }].sort((x, y) => (x.n < y.n ? -1 : 1));
console.log(sorted.map((s) => `${s.n}${s.v}${s.w}`).join());
const eq = [{ a: 1 }, { a: 1, b: 2 }];
console.log("b" in eq[0], "b" in eq[1], { ...eq[0], c: 1 });
const cl = structuredClone([{ a: 1 }, { b: [1] }]);
console.log(cl);
let n = 0;
const eff = [{ a: ++n }, { a: ++n, b: ++n }];
console.log(n, eff);
const dates = [{ at: new Date(0) }, { at: null, why: "x" }];
console.log(dates[0].at.getTime(), dates[1].why);
function f(o) {
    return o.length;
}
console.log(f([{ x: 1 }, { x: 2, y: 3 }]));
const m = new Map([["a", [{ k: 1 }, { k: 2, l: 3 }]]]);
console.log(m.get("a")[1].l);
const lits = [
    { t: "a", v: 1 },
    { t: "b", w: 2 },
];
for (const l of lits) {
    if (l.t === "a") {
        console.log(l.v);
    }
    else {
        console.log(l.w);
    }
}
const ta = [{ x: 1 }, { x: 2, y: 3 }];
console.log(ta[1].y, ta.length);
async function g() {
    return [{ r: 1 }, { r: 2, e: "bad" }];
}
console.log(await g());
