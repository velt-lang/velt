const known = { a: 1 };
const n = { b: 3 };
const base = [{ a: 1 }];
console.log(JSON.stringify([known, { a: 2, ...n }]));
console.log(JSON.stringify([...base, { a: 2, ...n }]));
console.log(JSON.stringify([{ a: 1 }, { a: 2, ...n }]));
console.log(JSON.stringify([{ a: 2, ...n }, { a: 1 }]));
console.log(JSON.stringify([known, { ...known, a: 5 }]));
console.log(JSON.stringify([known, { ...known, ...n, a: 5 }, { a: 6 }]));
const rows = [known, { a: 2, ...n }];
for (const r of rows) {
    console.log("b" in r, "b" in r ? r.b : r.a);
}
const h = { a: 1, f: (x) => x + 1 };
const hs = [h, { ...h, f: (x) => x * 2 }];
console.log(hs.map((q) => q.f(5)).join());
function g(c) {
    if (c) {
        return { a: 1 };
    }
    return { a: 2, b: "x" };
}
const u = g(false);
console.log("b" in u ? u.b : "none", g(false).b, g(true).b);
