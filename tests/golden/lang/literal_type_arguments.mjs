function last(a, b) {
    return b;
}
function pick(first, a, b) {
    return first ? a : b;
}
function either(a, b) {
    return b;
}
function level(a, b) {
    return a < b ? b : a;
}
function some(a, b) {
    return b === undefined ? [
        a
    ] : [
        a,
        b
    ];
}
const title = last("title", "year");
const three = pick(true, last("a", "b"), "c");
const open = either("x", "y");
const wide = either("x", "y");
const same = either("y", "y");
const num = level(2, 1);
const count = either(5, 6);
const text = last("p", "q");
const list = some("m", "n");
const plain = last("k", "l");
const again = plain;
console.log(title, three, open, wide, same, num, count, text, list, plain, again);
