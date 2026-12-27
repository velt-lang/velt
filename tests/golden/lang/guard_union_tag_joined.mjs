// Node twin of guard_union_tag_joined.velt.
function isMsg(x) {
    return typeof x === "object" && x !== null && "kind" in x;
}
function tagFirst(x) {
    if (!isMsg(x)) {
        return "no";
    }
    if (x.kind === "c" || x.kind === "d") {
        return x.kind;
    }
    return x.kind + (x.kind === "a" ? x.v : x.s);
}
function tagHeld(x) {
    if (!isMsg(x) || x.kind === "c" || x.kind === "d") {
        return "no";
    }
    const k = x.kind;
    return k + (x.kind === "a" ? x.v : x.s);
}
function valueHeld(x) {
    if (!isMsg(x) || x.kind === "c" || x.kind === "d") {
        return "no";
    }
    const q = x.kind === "a" ? x.v : x.s;
    return x.kind + q + (q + x.kind);
}
function oneText(x) {
    if (!isMsg(x)) {
        return "no";
    }
    return x.kind + (x.kind === "a" ? x.v : "q");
}
function objects(x) {
    if (!isMsg(x)) {
        return "no";
    }
    if (x.kind === "c") {
        return x.kind + x.o.d + x.o + (x.n ?? "none");
    }
    if (x.kind === "d") {
        return x.kind + x.list + x.list.length + (x.next && x.next.kind + tagFirst(x.next));
    }
    return x.kind;
}
function switched(x) {
    if (!isMsg(x)) {
        return "no";
    }
    let out = "";
    switch(x.kind){
        case "a":
            out += x.kind + x.v;
            break;
        case "b":
            out += x.kind + x.s;
            break;
        default:
            out += x.kind + (x.kind === "c" ? x.o.d : x.list.length);
    }
    return out;
}
function inTest(x) {
    return isMsg(x) && x.kind === "a" ? x.kind + x.v : "none";
}
function declared(x) {
    if (x.kind === "c" || x.kind === "d") {
        return x.kind;
    }
    return x.kind + (x.kind === "a" ? x.v : x.s);
}
const all = [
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
        o: {
            d: null
        }
    },
    {
        kind: "c",
        n: 2,
        o: {
            d: "e"
        }
    },
    {
        kind: "d",
        list: [
            1,
            2
        ],
        next: {
            kind: "a",
            v: 7
        }
    },
    {
        kind: "d",
        list: [],
        next: null
    }
];
for (const x of [
    ...all,
    5
]){
    const u = x;
    console.log(tagFirst(u), tagHeld(u), valueHeld(u), oneText(u), objects(u), switched(u), inTest(u));
}
console.log(all.map(declared).join());
