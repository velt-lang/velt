function isMsg(x) {
    return typeof x === "object" && x !== null && "kind" in x;
}
function isA(x) {
    return isMsg(x) && x.kind === "a";
}
const msgs = [
    {
        kind: "a",
        v: 1
    },
    {
        kind: "b",
        s: "q"
    },
    {
        kind: "c",
        list: [
            1,
            2
        ]
    },
    {
        kind: "c",
        list: [],
        opt: "o"
    },
    5,
    null,
    "s"
];
function sw(x) {
    if (!isMsg(x)) return "no";
    switch(x.kind){
        case "a":
            return "a" + (x.v + 1);
        case "b":
            return "b" + x.s.length;
        case "c":
            return "c" + x.list.length + (x.opt ?? "-");
        default:
            {
                const n = x;
                return n;
            }
    }
}
function steps(x) {
    if (!isMsg(x)) return "no";
    if (x.kind === "a") return "a" + x.v;
    switch(x.kind){
        case "b":
            return "b" + x.s;
        default:
            return "c" + x.list.join("+");
    }
}
function either(x) {
    if (isMsg(x) && (x.kind === "a" || x.kind === "b")) return x.kind === "a" ? "A" + x.v : "B" + x.s;
    return "other";
}
function neither(x) {
    if (!isMsg(x) || x.kind === "a" || x.kind === "b") return "-";
    if (x.opt) return x.opt.toUpperCase();
    return String(x.opt) + x.list.length;
}
function second(x) {
    if (!isMsg(x)) return "no";
    if (isA(x)) return "A" + x.v;
    return x.kind === "b" ? x.s : x.kind === "c" ? x.list.length + "" : "a";
}
function closure(x) {
    if (!isMsg(x)) return "no";
    if (x.kind !== "c") return "x";
    const f = ()=>x.list.map((n)=>n * 2).join();
    return f();
}
function loop(xs) {
    let t = 0;
    for (const x of xs){
        if (!isMsg(x)) continue;
        if (x.kind === "b") {
            t += 100;
            continue;
        }
        if (x.kind === "a") t += x.v;
        else t += x.list.length * 10;
    }
    return t;
}
function re(x) {
    let y = x;
    if (isMsg(y) && y.kind === "a") {
        const was = y.v;
        y = "str";
        return was + ":" + typeof y;
    }
    return typeof y;
}
for (const m of msgs)console.log(sw(m), steps(m), either(m), neither(m), second(m), closure(m), re(m));
console.log(loop(msgs));
