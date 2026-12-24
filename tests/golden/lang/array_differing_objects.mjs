// An array literal of object literals that differ (#5854): its element type has every field of any of
// them, absent where one leaves it out, also nested, with spreads, `null`, conditionals and other
// elements beside them.
const m = [{ n: 1 }, { n: "x" }];
console.log(m.map((x) => typeof x.n).join(), m);
const nul = [{ v: 1 }, { v: null }, { v: undefined }];
console.log(nul, JSON.stringify(nul));
const deep = [{ p: { x: 1 } }, { p: { x: 2, y: 3 } }];
console.log(JSON.stringify(deep));
const nest = [{ kids: [{ a: 1 }] }, { kids: [{ a: 2, b: 3 }] }, { kids: [] }];
console.log(JSON.stringify(nest));
const base = { z: 9 };
const sp = [{ ...base, a: 1 }, { ...base }, { ...base, b: true }];
console.log(JSON.stringify(sp), sp);
const on = true;
const c = [{ a: 1 }, on ? { a: 2, b: 3 } : { a: 4 }];
console.log(JSON.stringify(c));
const withNull = [{ a: 1 }, null, { b: 2 }];
console.log(withNull, withNull[2].b);
function mk(l) {
    return l;
}
console.log(mk([{ a: 1 }, { a: 2, b: 3 }])[1].b);
const w = [{ a: 1 }, { a: 2, b: 3 }];
w[0].b = 7;
w.push({ a: 5 });
w.push({ a: 5, b: 6 });
console.log(JSON.stringify(w));
const u = [{ a: 1 }, { b: 2 }];
console.log(u);
const [p, q] = [{ a: 1 }, { a: 2, b: 5 }];
console.log(p.a, q.b);
const fnl = [{ name: "a", run: () => 1 }, { name: "b" }];
console.log(fnl.map((f) => (f.run ? f.run() : 0)).join());
const same = xs2();
function xs2() {
    return [
        { t: "a", n: 1 },
        { t: "b", s: "q" },
    ];
}
console.log(same
    .filter((e) => e.t === "b")
    .map((e) => e.s)
    .join());
const t1 = [{ a: [1] }, { a: ["s"] }];
console.log(JSON.stringify(t1));
const cond = on ? { a: 1 } : { a: 1, b: 2 };
console.log(cond);
function nr(x) {
    const o = x !== null ? { a: x } : { b: "none" };
    const l = [{ a: 1 }, x !== null ? { a: x, c: true } : { b: "none" }];
    return (o.a ?? 0) + (l[1].a ?? 100);
}
console.log(nr(5), nr(null));
const c3 = on ? { k: 1 } : on ? { k: 2, l: 3 } : null;
console.log(c3?.l, c3);
let c4 = on ? { m: 1 } : { m: "s" };
console.log(typeof c4.m);
const known = { a: 0 };
const l1 = [known, { a: 1 }, { a: 1, b: 2 }];
console.log(l1, l1[2].b);
const l2 = [{ x: 1 }, 5, { y: 2 }];
for (const e of l2) {
    if (typeof e === "number") {
        console.log("n", e);
    }
    else {
        console.log(e.x, e.y);
    }
}
const l3 = [{ x: 1 }, "s", [1], { x: 2, y: "t" }];
console.log(JSON.stringify(l3), l3.length);
const l4 = [{ v: [{ a: 1 }] }, { v: null }, { v: "none", w: 1 }];
console.log(JSON.stringify(l4));
const k = "dyn";
const l6 = [{ [k]: 1 }, { [k]: 2, c: 3 }];
console.log(JSON.stringify(l6));
