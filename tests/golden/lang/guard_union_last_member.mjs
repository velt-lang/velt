// Node twin of guard_union_last_member.velt.
function isMsg(x) {
    return typeof x === "object" && x !== null && "kind" in x;
}
function read(x) {
    if (!isMsg(x)) {
        return "no";
    }
    if (x.kind === "a") {
        if (x.kind === "a" || x.kind === "b") {
            return "in" + x.v;
        }
        return "out" + x.v;
    }
    if (x.kind === "c") {
        if ("v" in x) {
            return "v";
        }
        return x.kind + (x.n ?? "none");
    }
    if (x.kind !== "b") {
        return "never";
    }
    return x.s;
}
function written(x) {
    if (!isMsg(x)) {
        return "no";
    }
    if (x.kind === "b") {
        if (!(x.kind === "b")) {
            x.s += "x";
            x.s = "y";
            x.o.z++;
            x.o.z = 4;
            x.list.push(1);
            x.list[0] = 2;
            const f = ()=>x.s;
            return f();
        }
        x.s += "!";
        x.o.z++;
        x.list.push(x.o.z);
    }
    return JSON.stringify(x);
}
function every(x) {
    if (!isMsg(x)) {
        return "no";
    }
    switch(x.kind){
        case "a":
            return "A";
        case "b":
            return "B";
        case "c":
            return "C";
        default:
            {
                const left = x;
                return left;
            }
    }
}
const all = [
    {
        kind: "a",
        v: 1
    },
    {
        kind: "b",
        s: "q",
        o: {
            z: 1
        },
        list: []
    },
    {
        kind: "c"
    },
    {
        kind: "c",
        n: 2
    }
];
for (const x of [
    ...all,
    5
]){
    const u = x;
    console.log(read(u), written(u), every(u));
}
