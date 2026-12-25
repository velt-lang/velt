function ask() {
    const plain = undefined;
    return plain === undefined;
}
console.log(ask(), ask(), ask());
function show(v) {
    return String(v);
}
console.log(show(null), show(undefined), show(undefined), show(null));
const a = {
    state: null,
    n: 1
};
const b = {
    state: undefined,
    n: 2
};
console.log(a, b, a.state === null, b.state === null);
