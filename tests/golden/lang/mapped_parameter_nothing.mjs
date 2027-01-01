function keys(o) {
    return Object.keys(o).length;
}
function numbers(o) {
    return Object.keys(o).length;
}
function some(o, n) {
    return Object.keys(o).length + n;
}
function optional(o) {
    return o === undefined ? "none" : "some";
}
console.log(keys({}), numbers({}), some({}, 2), optional(), optional({}));
console.log(keys({
    k: 1,
    l: "z"
}), numbers({
    a: 1
}));
