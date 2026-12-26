// Node twin of any_and_or_typed.velt: prints any_and_or_typed.out.
class Q {
    message = "m";
    n = 0;
}
function a(e, q) {
    return e && q.message || String(e);
}
function b(e, q) {
    const s = e && q.message || "none";
    return s;
}
function c(e, q) {
    return e && q.n || 7;
}
function d(e, f, q) {
    return e && f && q.message || "none";
}
function g(e, q) {
    return e && (q.n || q.message) || "none";
}
function h(e, q) {
    return e && q.message ? "y" : "n";
}
function i(e, q) {
    return e && q.message || e && "z" || "none";
}
function k(e) {
    return e && "lit" || "none";
}
function l(e, q) {
    return e && q || new Q();
}
function m(e, q) {
    return !!(e && q.message);
}
function take(s) {
    return s + "!";
}
const vals = [
    null,
    undefined,
    0,
    "",
    false,
    NaN,
    "x",
    5,
    {},
    [
        1
    ]
];
const q = new Q();
for (const v of vals){
    console.log(a(v, q), b(v, q), c(v, q), d(1, v, q), d(v, 1, q), g(v, q), h(v, q), i(v, q), k(v), l(v, q) === q, m(v, q));
    console.log(take(v && q.message || "no"), `${v && q.message || "no"}`);
}
q.message = "";
for (const v of vals){
    console.log(a(v, q), b(v, q), d(v, v, q));
}
