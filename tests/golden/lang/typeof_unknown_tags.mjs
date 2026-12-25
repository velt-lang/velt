// check: no leaks
// `typeof x === tag` on an `unknown` (a variable, a field, a copy) narrows for every tag, and so
// does a `case` of `switch (typeof x)` (#5396).
const K = Symbol("k");
class H {
    v;
    constructor(v) {
        this.v = v;
    }
}
function a(x) {
    if (typeof x !== "symbol") {
        return "no";
    }
    return x.toString() + (x.description ?? "");
}
function b(x) {
    return typeof x === "bigint" ? (x + BigInt(1)).toString() : "nb";
}
function c(x) {
    return typeof x === "undefined" ? "u" + x : "d";
}
function d(h) {
    const v = h.v;
    if (typeof v === "symbol") {
        return String(v.description);
    }
    return "n";
}
function e(h) {
    if (typeof h.v === "symbol") {
        return String(h.v.description);
    }
    return "n";
}
function f(x) {
    if (typeof x === "symbol") {
        return x.description ?? "undefined";
    }
    return "n";
}
function g(x) {
    switch (typeof x) {
        case "symbol":
            return x.description ?? "-";
        case "bigint":
            return String(x * BigInt(2));
        case "string":
            return x;
        default:
            return "?";
    }
}
function h(x) {
    return typeof x === "symbol" && x === K;
}
function i(x) {
    return typeof x === "symbol" ? x.toString() : String(x);
}
function j(x) {
    return "symbol" === typeof x ? x.toString() : "n";
}
const m = new Map([[K, 5]]);
function k(x) {
    return typeof x === "symbol" ? m.get(x) : undefined;
}
for (const v of [K, "s", BigInt(1), undefined, 1, null, Symbol()]) {
    console.log(a(v), b(v), c(v), d(new H(v)), e(new H(v)), f(v), g(v), h(v), j(v), k(v));
}
console.log(i(K), i("s"), i(2));
function byTag(x) {
    switch (typeof x) {
        case "string":
            return x.toUpperCase();
        case "number":
        case "bigint":
            return "num " + String(x);
        case "boolean":
            return x ? "yes" : "no";
        case "symbol":
            return x.toString();
        case "undefined":
            return "undef " + x;
        case "function":
            return "fn";
        case "object":
            return x === null ? "null" : "obj " + Object.keys(x).length;
        default:
            return "?";
    }
}
function anyByTag(x) {
    switch (typeof x) {
        case "string":
            return x.length;
        case "number":
            x = "abc";
            return x.length;
        default:
            return -1;
    }
}
function fallsThrough(x) {
    switch (typeof x) {
        case "number":
            x = "s" + x;
        case "string":
            return String(x);
    }
    return "end";
}
console.log(byTag("a"), byTag(1), byTag(true), byTag(Symbol("q")), byTag(undefined), byTag(() => 1), byTag(null), byTag({ a: 1 }), byTag([1, 2]));
console.log(anyByTag("ab"), anyByTag(1), anyByTag(null), fallsThrough(1), fallsThrough("t"), fallsThrough(null));
