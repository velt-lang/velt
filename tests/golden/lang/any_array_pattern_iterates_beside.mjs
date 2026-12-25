// Node twin of any_array_pattern_iterates_beside.velt.
function* counted() {
    try {
        yield 1;
        yield 2;
        yield 3;
    } finally{
        console.log("closed");
    }
}
const generator = counted();
const [a, b] = generator;
console.log(a, b);
const set = new Set([
    5,
    6
]);
const [c, d] = set;
const nested = {
    x: "😀b",
    y: [
        new Map([
            [
                1,
                2
            ]
        ])
    ]
};
const { x: [e, f], y: [[[g, h]]] } = nested;
console.log(c, d, e, f, g, h);
let i;
[i, [i]] = [
    1,
    "q"
];
console.log(i);
const tenfold = new Proxy([
    1,
    2,
    3
], {
    get (t, k, r) {
        return typeof k === "string" && /^[0-9]+$/.test(k) ? t[k] * 10 : Reflect.get(t, k, r);
    }
});
const [j, k] = tenfold;
const [[l], [m]] = [
    tenfold,
    "mn"
];
console.log(j, k, l, m);
try {
    const [n] = 5;
    console.log("not thrown", n);
} catch (e) {
    console.log(e instanceof TypeError);
}
