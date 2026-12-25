function a(k) {
    return k.length;
}
function b(k) {
    return k ? k.length : -1;
}
function c(k) {
    return k ? k.length : -1;
}
function d(k) {
    return k ? k.length : -1;
}
function e(k) {
    if (!k) {
        return -1;
    }
    return k.length;
}
function g(k) {
    return k ? (typeof k === "string" ? k.toUpperCase() : k.join("-")) : String(k);
}
function h(o) {
    return o.k ? o.k.length : -1;
}
function i(k) {
    return k ? (typeof k === "number" ? k : k.v) : -1;
}
function j(k) {
    return k ? k.length : -1;
}
function l(k) {
    return k ? k.length : -1;
}
function n(k) {
    return String(k && k.length);
}
function o(k) {
    return k || "dflt";
}
function p(k) {
    while (k) {
        return k.length;
    }
    return -1;
}
function parts(k) {
    return k ? "text " + k : [1, 2, 3];
}
console.log(parts(0).length, parts(1).length, (parts(0) || "x").length);
console.log(a("ab"), a([1]), b("ab"), b(false), b([]), c(null), c("x"), c(undefined), d(""), d("s"), d([1]), e(""), e(false), e("q"), e([1, 2]));
console.log(g("a"), g([1, 2]), g(null), g(false), g(""), g(undefined), h({}), h({ k: false }), h({ k: "abc" }), h({ k: [1] }), i(0), i(3), i({ v: 4 }), i(false), i(null));
console.log(j(["a"]), j(false), j(""), l("ab"), l(""), l(null), n("ab"), n(null), n(false), n(""), n(undefined), n([1, 2, 3]), o(""), o([1]), o(null), p("abc"), p(false));
class Named {
    n = 4;
}
// `a && b` is `a` only where `a` is falsy: no object or array.
function lengthOr(v) {
    return v && v.length;
}
function memberOr(v) {
    return v && (typeof v === "string" ? v.length : v.n);
}
function bigOr(v) {
    return v && 3;
}
function nullOr(v) {
    return v && 3;
}
console.log(lengthOr(""), lengthOr("ab"), lengthOr([1]), lengthOr(null));
console.log(memberOr(undefined), memberOr(""), memberOr("abc"), memberOr(new Named()));
console.log(bigOr(BigInt(0)), bigOr(BigInt(1)), bigOr([1]), bigOr(null), nullOr(null), nullOr([]));
