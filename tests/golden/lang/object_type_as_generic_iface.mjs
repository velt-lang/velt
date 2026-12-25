function handler(h) {
    return h;
}
const date = handler({
    name: "date",
    test: (v)=>v instanceof Date,
    write: (d)=>d.toISOString(),
    read: (s)=>new Date(s)
});
console.log(date.name, date.tag, date.test(new Date(0)), date.test(1), date.write(new Date(0)));
console.log(date.read?.("1970-01-02T00:00:00.000Z").getTime());
const text = handler({
    name: "text",
    tag: "t",
    test: (v)=>v === null || typeof v === "string",
    write: (v)=>v ?? "none",
    read: (e)=>e === "none" ? null : e
});
console.log(text.write(null), text.write("x"), text.read?.("none"), text.read?.("y"), text.tag);
const loose = handler({
    name: "loose",
    test: (v)=>true,
    write: (v)=>v.q
});
console.log(loose.write({
    q: 5
}), loose.read === undefined);
const all = [
    date,
    handler({
        name: "neg",
        test: (v)=>typeof v === "number",
        write: (v)=>-v
    })
];
console.log(all[0].write(new Date(5)), all[1].write(4), all.map((h)=>h.name).join());
function box(v) {
    let cur = v;
    const o = {
        get: ()=>cur,
        set: (n)=>{
            cur = n;
        },
        tag: "box"
    };
    return o;
}
const n = box(1);
n.set(5);
const u = box(undefined);
console.log(n.get(), n.tag, u.get());
u.set("s");
const list = box({
    xs: [
        1
    ]
});
list.get().xs.push(2);
console.log(u.get(), list.get());
function pair(first) {
    const o = {
        swap: (p)=>({
                a: p.b,
                b: p.a
            }),
        first
    };
    return o;
}
const p = pair((xs, m)=>m.get("k") ?? xs[0]);
console.log(p.swap({
    a: 1,
    b: "q"
}), p.first([
    9
], new Map()), p.first([
    9
], new Map([
    [
        "k",
        "v"
    ]
])));
const same = pair((xs)=>xs[1]);
console.log(same.swap({
    a: 1,
    b: 2
}), same.first([
    1,
    2
], new Map()));
