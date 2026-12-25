function id(x) {
    return x;
}
function filled(h) {
    let v = h.s;
    v ??= "d";
    let w = h.s;
    w ||= "or";
    let x = h.s;
    x = x ?? "value";
    let y = h.s;
    y = "a" + (y ?? "");
    let z = h.n;
    z = (z ?? 0) + 1;
    let t = h.s;
    if (!t) {
        t = "test";
    }
    let q = h.n;
    q &&= q + 1;
    console.log(v.length, w.length, x.length, y.length, z + 1, t.length, q);
    return v;
}
console.log(filled({}), filled({
    s: "text",
    n: 4
}));
function taken(h) {
    const v = h.p;
    if (v !== undefined) {
        const a = [
            v
        ];
        const o = {
            v
        };
        const m = new Map([
            [
                "a",
                v
            ]
        ]);
        const w = v;
        const typed = v;
        let set;
        set = v;
        console.log(typed.id, set.id);
        console.log(a[0].id, o.v.id, id(v).id, m.get("a")?.id, [
            v
        ].map((x)=>x.id), w.id);
        v.name = "set";
        console.log(v.name, {
            ...v
        });
    }
    if (typeof v === "object") {
        console.log([
            v
        ][0].name);
    }
    if (v) {
        console.log([
            v
        ][0].name, {
            v
        }.v.id);
    }
    const all = [
        v,
        v
    ];
    console.log(all.length, all[0]?.id);
}
taken({
    p: {
        id: 3
    }
});
taken({});
