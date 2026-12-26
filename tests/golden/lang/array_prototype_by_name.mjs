// Node twin of array_prototype_by_name.velt: prints its .out.

const xs = [
    1
];
const push = Array.prototype["push"];
if (typeof push === "function") {
    console.log(push.call(xs, 2), push.apply(xs, [
        3,
        4
    ]));
}
console.log(xs);
const slice = Array.prototype.slice;
console.log(slice.call(xs, 1), slice.apply(xs, [
    0,
    2
]), xs.length);
const join = Array.prototype["join"];
console.log(join.call(xs, "-"), join.call([
    "a",
    "b"
], "+"));
const plain = (a, b)=>a + b;
console.log(plain.call(null, 1, 2), plain.apply(undefined, [
    3,
    4
]));
console.log(Object.getPrototypeOf(xs) === Array.prototype);
