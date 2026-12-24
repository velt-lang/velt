function cast(x) {
    return x;
}
function size(x) {
    return x.length;
}
const xs = [
    1,
    2,
    3
];
console.log(cast(xs).length, size(xs));
const kept = cast(xs);
xs.push(4);
console.log(kept.length);
kept.length = 1;
console.log(xs.length, xs);
