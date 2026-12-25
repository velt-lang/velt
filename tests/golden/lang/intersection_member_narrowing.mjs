// A member of an intersection's part (`P & { n?: number }`) is narrowed as a field is: by a check,
// an assignment, `??=`, `typeof`, `instanceof` and a tag, also where its type is a type parameter.
// Expected output: Node's.
function w(p) {
    p.extra = "W" + 1;
    return p.extra;
}
const o = { extra: "z" + 1 };
console.log(w(o), o.extra);
function nn(p) {
    p.n ??= 4;
    return p.n + 1;
}
console.log(nn({ s: 1 }), nn({ s: 1, n: 7 }));
function r(p, s) {
    return p.c === undefined ? "none" : s(p.c);
}
console.log(r({ c: "kk" + 1 }, (c) => c), r({ s: 1 }, (c) => c));
function inc(p) {
    if (p.a != null) {
        p.a += 1;
        p.a++;
        return p.a;
    }
    p.a = 10;
    p.a -= 1;
    return p.a;
}
console.log(inc({ k: 1 }), inc({ k: 1, a: 3 }));
function lg(p) {
    p.s ||= "or";
    const x = p.s;
    p.s &&= "and";
    p.s ??= "nn";
    return x + p.s;
}
console.log(lg({ k: 1 }), lg({ k: 1, s: "" }), lg({ k: 1, s: "q" }));
function val(p) {
    const y = (p.s = "v");
    const z = p.s;
    const w = (p.s ??= "w");
    return y + z + w;
}
console.log(val({ k: 1 }));
function un(p) {
    p.u = "str";
    if (typeof p.u === "string") {
        return p.u.length;
    }
    return -1;
}
console.log(un({ k: 1 }));
function lp(p) {
    let out = "";
    p.s = "0";
    for (let i = 0; i < 3; i++) {
        out += p.s ?? "-";
        p.s = i % 2 === 0 ? undefined : "x";
    }
    return out;
}
console.log(lp({ k: 1 }));
class Cls {
    v = 1;
}
function all(p) {
    const out = [];
    out.push(p.s ? p.s.toUpperCase() : "-");
    out.push(String(p.n !== undefined && p.n > 1));
    out.push(String(p.c?.v ?? 0), String(p.c ? p.c.v : 0));
    out.push(String((p.xs ?? []).length), String(p.xs?.map((x) => x + 1).join("+")));
    out.push(String(p.f ? p.f(2) : 0), String(p.f?.(3)));
    out.push(String(p.o?.a?.b), String(p.b === true), String(!p.b));
    if (!p.s) {
        return out.join();
    }
    out.push(p.s.length + p.s + p.s);
    if (p.xs) {
        for (const x of p.xs) {
            out.push(String(x));
        }
    }
    if (p.xs && p.xs.length > 1) {
        out.push(String(p.xs[1]));
    }
    if (p.c instanceof Cls) {
        out.push("inst" + p.c.v);
    }
    if (typeof p.n === "number") {
        out.push((p.n + 1).toFixed(1));
    }
    if (Array.isArray(p.xs)) {
        out.push("arr" + p.xs.length);
    }
    const g = () => p.s?.length ?? 0;
    out.push(String(g()), `${p.s}`, "a" + p.s);
    return out.join();
}
console.log(all({ k: 1 }));
console.log(all({
    k: 1,
    s: "s",
    n: 4,
    c: new Cls(),
    xs: [5, 6],
    f: (n) => n * 2,
    o: { a: { b: 7 } },
    b: true,
}));
function parts(p) {
    if (p.inner) {
        p.inner.v += 1;
        p.inner.w = "W!";
    }
    if (p.list) {
        p.list.push("z");
        p.list[0] = "first";
    }
    p.list ??= ["new"];
    p.list.push("more");
    p.inner = { v: 100 };
    p.inner.v++;
    return `${p.inner.v} ${p.list.length} ${p.list[0]}`;
}
const inner = { v: 1 };
const list = ["held"];
const held = {
    k: 1,
    inner,
    list,
};
console.log(parts(held), inner, list, held.inner, held.list === list);
const bare = {
    k: 1,
    inner: { v: 0 },
};
console.log(parts(bare), bare);
function tags(p) {
    if (p.ev && p.ev.tag === "a") {
        return "a" + (p.ev.x ?? "-");
    }
    if (p.ev && p.ev.tag === "b") {
        return "b" + (p.ev.y ?? "-");
    }
    return "none";
}
console.log(tags({ k: 1 }), tags({ k: 1, ev: { tag: "a", x: 1 } }), tags({ k: 1, ev: { tag: "b" } }));
