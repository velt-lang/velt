// The Node twin of bound_primitive_contexts.velt.
"use strict";
// A value of a type parameter bounded by a primitive in more places its primitive goes (#4025):
// an index, a std method's integer argument, a spread into a rest parameter, `switch` cases,
// `as number` and `as string`, and a bound that is another bounded type parameter.
function used(x, s) {
    const parts = [s[x], s.slice(x).length, "abc".charCodeAt(x), "abc".slice(x), "ab".repeat(x)];
    const more = ["a".padEnd(x, "-"), s.at(x), [0, 0, 0].fill(1, x).join(), Math.max(...[x])];
    return parts.join("") + more.join("");
}
function sw(x) {
    switch (x) {
        case 1:
            return "one";
        default:
            return "other";
    }
}
function sws(x) {
    switch (x) {
        case "a":
            return "A";
        default:
            return "B";
    }
}
function swAny(x) {
    switch (x) {
        case "a":
            return "A";
        default:
            return "?";
    }
}
function cast(x) {
    return x + 1;
}
function castStr(x) {
    return x.toUpperCase();
}
function chain(a, b) {
    const n = b;
    return n + (a + b);
}
function chainStr(b) {
    const t = b;
    return t;
}
function spread(xs) {
    return Math.max(...xs);
}
console.log(used(1, ["p", "q"]), sw(1), sw(2), sws("a"), sws("b"), swAny("a"), swAny("z"));
console.log(cast(2), castStr("b"), chain(1, 2), chainStr("s"), spread([3, 9, 4]));
