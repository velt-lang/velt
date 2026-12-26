// Node twin of guard_tag_destructured.velt.
function isMsg(x) {
    return typeof x === "object" && x !== null && "kind" in x;
}
function isPart(x) {
    return typeof x === "object" && x !== null && "on" in x;
}
function parts(x) {
    if (!isMsg(x)) {
        return "no";
    }
    if (x.kind === "a") {
        const { kind, on: renamed, ...rest } = x;
        return kind + renamed + JSON.stringify(rest);
    }
    if (x.kind === "b") {
        const { kind: k = "b", inner: { tag, n }, s } = x;
        return k + tag + n + s;
    }
    let out = "";
    for (const { tag, m = "none" } of x.list){
        out += tag + m;
    }
    const { kind } = x;
    return kind + out;
}
function one(x) {
    if (!isPart(x)) {
        return "no";
    }
    const { v, kind } = x;
    let on;
    ({ on } = x);
    return kind + v + on;
}
const all = [
    {
        kind: "a",
        v: 2,
        on: true
    },
    {
        kind: "b",
        s: "q",
        inner: {
            tag: "in",
            n: 3
        }
    },
    {
        kind: "c",
        list: [
            {
                tag: "x",
                m: "m"
            },
            {
                tag: "x"
            }
        ]
    },
    5
];
console.log(all.map(parts).join(" "), all.map(one).join(" "));
const { kind: first } = all[0];
const { on } = all[0];
console.log(first, on);
const seen = [];
const proxy = new Proxy({
    kind: "a",
    v: 2,
    on: true
}, {
    get (t, k, r) {
        seen.push(String(k));
        return Reflect.get(t, k, r);
    }
});
const { kind, v } = proxy;
console.log(kind, v, seen.join());
