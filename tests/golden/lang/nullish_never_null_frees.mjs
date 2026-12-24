// Node twin of nullish_never_null_frees.velt.
const long = "a text that is long enough for the heap ";
function second(m) {
    const v = m.get("k");
    if (v === undefined) {
        return true;
    }
    const first = v;
    const u = first;
    const w = u ?? {
        a: "other"
    };
    return w === undefined;
}
function kept(n) {
    const u = {
        a: long + n
    };
    const w = u ?? {
        a: "other"
    };
    const x = {
        a: long + (n + 1)
    };
    const list = [
        x ?? {
            a: "other"
        }
    ];
    const y = {
        a: long + (n + 2)
    };
    const o = {
        p: y ?? {
            a: "other"
        }
    };
    return [
        w.a,
        list[0].a,
        o.p.a
    ].join("|");
}
function given(u) {
    return u ?? {
        a: "other"
    };
}
function read(xs, n) {
    const s = long + n;
    const fs = {
        f: ()=>s
    };
    const u = {
        a: s + n
    };
    const pair = [
        s + n,
        n
    ];
    let t = (xs ?? [
        "other"
    ]).length + (s ?? "other").length + (u ?? {
        a: "other"
    }).a.length;
    t += (pair ?? [
        "other",
        1
    ])[0].length;
    if (xs ?? [
        "other"
    ]) {
        t += 1000;
    }
    if (fs.f ?? (()=>"other")) {
        t += 10000;
    }
    return t + xs.length;
}
function twice(n) {
    const u = {
        a: long + n
    };
    const v = {
        a: long + (n + 1)
    };
    const w = u ?? v ?? {
        a: "other"
    };
    const again = u ?? v;
    again.a += "!";
    return w.a + (w === again) + v.a.length;
}
const m = new Map([
    [
        "k",
        {
            a: long + 1
        }
    ]
]);
console.log(second(m), second(m), m.size);
console.log(kept(1));
console.log(given({
    a: long + 4
}).a);
console.log(read([
    long + 5
], 6));
console.log(twice(7));
