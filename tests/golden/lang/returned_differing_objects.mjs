// The object literals a function without a written result type returns, which differ (#5896): a field
// one of them leaves out reads as `undefined`, from functions, closures, methods and async functions,
// and a test still tells them apart. Then literals beside a spread or a variable of another type.
function f(x) {
    if (x) {
        return { a: 1 };
    }
    return { a: 1, b: 2 };
}
console.log(f(true).b, f(false).b, f(true), f(false), JSON.stringify([f(true), f(false)]));
const { a, b } = f(false);
const { b: none } = f(true);
console.log(a, b, none);
const g = (n) => {
    if (n < 0) {
        return { error: "neg" };
    }
    if (n === 0) {
        return null;
    }
    return { value: n, half: n / 2 };
};
for (const n of [-1, 0, 4]) {
    const r = g(n);
    console.log(r?.error, r?.value, r === null ? "null" : r.half);
}
const r2 = g(4);
if (r2 && "half" in r2 && r2.half !== undefined) {
    console.log(r2.half + 1);
}
async function h(ok) {
    if (!ok) {
        return { ok, err: "no" };
    }
    await Promise.resolve();
    return { ok, data: [1, 2] };
}
const hr = await h(true);
console.log(hr.ok, hr.data?.length, hr.err);
const he = await h(false);
console.log(he.ok, he.data, he.err);
class S {
    static parse(s) {
        if (s === "") {
            return { ok: false, msg: "empty" };
        }
        return { ok: true, len: s.length, sub: { s } };
    }
    m(q) {
        if (q) {
            return { q };
        }
        return { q, extra: [q] };
    }
}
console.log(S.parse("").msg, S.parse("abc").len, S.parse("abc").sub?.s, new S().m(false).extra, new S().m(true).extra);
console.log([1, 2, 3]
    .map((n) => {
    if (n % 2) {
        return { odd: n };
    }
    return { even: n, sq: n * n };
})
    .map((o) => o.even ?? o.odd)
    .join());
const mixed = (n) => {
    if (n > 0) {
        return { p: n };
    }
    return { p: "neg", z: true };
};
console.log(typeof mixed(1).p, typeof mixed(-1).p, mixed(-1).z);
const base = [{ a: 1 }];
const xs = [...base, { a: 2, b: 3 }];
console.log(xs, xs.length, xs.map((x) => x.a).join(), JSON.stringify(xs));
const known = { a: 0 };
const l1 = [known, { a: 1, b: 2 }, { a: 3 }];
console.log(l1, l1[2].a);
const ps = [{ id: 1 }];
const more = [...ps, { id: 2, n: "x" }, { id: 3 }];
console.log(more, more[1].n);
const w = [...base, { a: "s" }];
console.log(w.map((x) => typeof x.a).join());
const o = [...["x"], { a: 1 }];
console.log(o);
const inOrder = [{ a: 1 }, ...base, { b: 2 }];
console.log(JSON.stringify(inOrder));
for (const x of xs) {
    if ("b" in x) {
        console.log("has b", x.b);
    }
}
// Arrays of them, as elements.
const grid = [[{ a: 1 }], [{ a: 2, b: 3 }]];
console.log(grid, grid[1][0].a);
console.log(JSON.stringify([[[{ a: 1 }]], [[{ a: 2, b: [3] }], []]]));
for (const row of [[{ n: 1 }], [{ n: 2, m: "x" }]]) {
    const r = row[0];
    console.log(r.n, "m" in r ? r.m : "none");
}
