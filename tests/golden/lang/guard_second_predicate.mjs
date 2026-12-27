// Node twin of guard_second_predicate.velt.
function isMsg(x) {
    return typeof x === "object" && x !== null && "kind" in x;
}
function isBig(x) {
    return x.kind === "a" && x.v > 10;
}
function isNum(x) {
    return isMsg(x) && x.kind === "a";
}
function use(x) {
    return "<" + x.kind + ">";
}
function rest(x) {
    if (!isMsg(x)) {
        return "no";
    }
    if (isBig(x)) {
        return "big" + x.v;
    }
    return x.kind + use(x);
}
function negated(x) {
    if (!isMsg(x)) {
        return "no";
    }
    if (!isBig(x)) {
        return use(x);
    } else {
        x.v++;
    }
    return "big" + x.v;
}
function both(x) {
    if (!isMsg(x)) {
        return "no";
    }
    const text = isNum(x) && isBig(x) ? x.v + "!" : x.kind;
    return text + (!isNum(x) || !isBig(x) ? use(x) : x.v);
}
const all = [
    {
        kind: "a",
        v: 2
    },
    {
        kind: "a",
        v: 20
    },
    {
        kind: "b",
        s: "q"
    },
    {
        kind: "c"
    },
    {
        kind: "c",
        n: 1
    },
    5
];
for (const x of all){
    console.log(rest(x), both(x), negated(x));
}
