function isRow(x) {
    return x == null || typeof x === "object";
}
function id(x) {
    if (!isRow(x)) return "not";
    if (x === undefined) return "undef";
    if (x === null) return "null";
    if (x.next) return x.id + ">" + x.next.id + (x.next.next === null ? "|" : x.next.next === undefined ? "." : ">" + x.next.next.id);
    return String(x.id);
}
console.log(id({
    id: 1
}), id({
    id: 1,
    next: {
        id: 2,
        next: null
    }
}), id({
    id: 1,
    next: {
        id: 2
    }
}), id({
    id: 1,
    next: {
        id: 2,
        next: {
            id: 3
        }
    }
}), id(null), id(undefined), id(4));
function truthy(x) {
    if (isRow(x)) {
        if (x) return x.id;
        return -1;
    }
    return -2;
}
console.log(truthy({
    id: 7
}), truthy(null), truthy(undefined), truthy(true));
function chain(x) {
    return isRow(x) ? `${x?.id} ${x?.next?.id ?? "none"}` : "?";
}
console.log(chain({
    id: 7,
    next: {
        id: 8
    }
}), chain(null), chain(3));
function isCfg(x) {
    return typeof x === "object" && x !== null;
}
function cfg(c) {
    if (!isCfg(c)) return "no";
    let r = "";
    if (c.opts) {
        r += c.opts.deep;
        if (c.opts.tag !== undefined) r += c.opts.tag.length;
    }
    if (c.opts?.tag) r += c.opts.tag;
    if (typeof c.n === "number") r += c.n.toFixed(2);
    else r += c.n.length;
    if (c.mode === "on") {
        const m = c.mode;
        r += m;
    }
    return r;
}
console.log(cfg({
    opts: {
        deep: true,
        tag: "tt"
    },
    mode: "on",
    n: 1
}), cfg({
    mode: "off",
    n: "four"
}), cfg(2));
class Node2 {
    id;
    next = null;
    constructor(id){
        this.id = id;
    }
}
function isOpt(x) {
    return typeof x === "object" && x !== null;
}
function isNum(x) {
    return typeof x === "number" || typeof x === "string";
}
function isMaybe(x) {
    return x === undefined || x instanceof Map || x instanceof Set;
}
function isTree(x) {
    return x === null || x instanceof Node2;
}
function opt(x) {
    if (!isOpt(x)) return "no";
    const parts = [];
    if (x.a !== undefined) parts.push(x.a === null ? "null" : x.a.trim());
    if (x.a) parts.push(x.a.length + "");
    if (typeof x.a === "string") parts.push(x.a.toUpperCase());
    if (x.b) {
        x.b.push(1);
        parts.push(x.b.length + "b");
    }
    if (x.b && x.b.length > 1) parts.push("" + x.b[0]);
    return parts.join();
}
const held = {
    a: " q ",
    b: [
        5
    ]
};
console.log(opt(held), held, opt({
    a: null
}), opt({}), opt(1));
function num(x) {
    if (!isNum(x)) return "no";
    let s = "";
    if (typeof x !== "string") s = (x * 2).toFixed(1);
    else s = x + "!";
    if (x === "k") s += "K";
    if (x === 3) s += "three";
    return s;
}
console.log(num(3), num("k"), num("j"), num(null));
function maybe(x) {
    if (!isMaybe(x)) return "no";
    if (x instanceof Map) return "m" + x.get("a");
    if (x) return "s" + x.has("a");
    return "u";
}
console.log(maybe(new Map([
    [
        "a",
        1
    ]
])), maybe(new Set([
    "a"
])), maybe(undefined), maybe(5));
function tree(x) {
    let t = 0;
    if (isTree(x)) {
        let c = x;
        while(c){
            t += c.id;
            c = c.next;
        }
        if (x) x.id = 100;
    }
    return t;
}
const t1 = new Node2(1);
t1.next = new Node2(2);
console.log(tree(t1), t1.id, tree(null), tree(4));
function err(e) {
    try {
        throw e;
    } catch (x) {
        if (isTree(x)) {
            if (x === null) return "nul";
            return "t" + x.id;
        }
        return "e";
    }
}
console.log(err(t1), err(null), err(2));
