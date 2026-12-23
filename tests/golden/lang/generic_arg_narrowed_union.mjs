// Node twin of generic_arg_narrowed_union.velt: prints its .out.

function g(x) {
    return x.t === "z" ? 1 : 2;
}
function f(y) {
    if (typeof y === "boolean") {
        return 50;
    }
    return g(y);
}
console.log(f(true), f({
    t: "z",
    v: 1
}));
function id(x) {
    return x;
}
function size(x) {
    return typeof x === "string" ? -1 : x.length;
}
function pick(u) {
    if (u === null || typeof u === "number") {
        return "none";
    }
    const kept = id(u);
    return kept.k === "a" ? "a" + kept.n : kept.s;
}
console.log(pick(null), pick(3), pick({
    k: "a",
    n: 1
}), pick({
    k: "b",
    s: "str"
}));
function rest(v) {
    if (typeof v === "boolean") {
        return "bool";
    }
    const both = [
        id(v),
        v
    ];
    return String(both.length) + size([
        v
    ]);
}
console.log(rest(true), rest("s"), rest(4));
class Box {
    value;
    constructor(value){
        this.value = value;
    }
}
function boxed(v) {
    if (v === null || v === undefined) {
        return null;
    }
    return new Box(v);
}
console.log(boxed(null), boxed("x")?.value, boxed(2)?.value);
