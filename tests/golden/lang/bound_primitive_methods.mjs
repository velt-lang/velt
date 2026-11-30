// The Node twin of bound_primitive_methods.velt.
function fix(x) {
    return x.toFixed(1);
}
function val(x) {
    return x.valueOf();
}
function up(s) {
    return s.toUpperCase();
}
function len(s) {
    return s.length;
}
function str(x) {
    return x.toString();
}
function sum(a, b) {
    return a + b;
}
function bool(b) {
    return b.toString();
}
console.log(fix(5), val(5), up("abc"), len("abcd"), str(7), sum(1, 2), bool(true));
console.log(up("a"), fix(3));
function shout(d) {
    return d.toUpperCase() + d.length;
}
function neg(x) {
    return -x * 2 + +x;
}
function less(a, b) {
    return a < b;
}
function cat(a, b) {
    return a + b;
}
function tpl(x) {
    return `${x.toFixed(2)}!`;
}
function chars(s) {
    const out = [];
    for (const c of s) {
        out.push(c);
    }
    return out;
}
function same(a, b) {
    return a === b;
}
function one(x) {
    return x === 1 || 2 === x;
}
class Fmt {
    show(x) {
        return x.toPrecision(3);
    }
}
async function later(s) {
    await null;
    return s.slice(1).padStart(4, "-");
}
const ints = (x) => x.toFixed(1);
function scaled(x) {
    return x * 1.5;
}
console.log(shout("up"), neg(4), less(1, 2), cat("a", "b"), tpl(1.005), chars("hey").join("|"));
console.log(same(3, 3), one(1), one(2), one(5));
console.log(new Fmt().show(3.14159), ints(2), scaled(3));
const n = 5;
console.log(n.valueOf(), "s".valueOf(), true.valueOf());
later("abc").then((s) => console.log(s));
