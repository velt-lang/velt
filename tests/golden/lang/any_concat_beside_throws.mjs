// Node twin of any_concat_beside_throws.velt.
const m = new Map([
    [
        "a",
        [
            1,
            2
        ]
    ]
]);
if (m instanceof Map) {
    m.forEach(([x, y], k)=>console.log(x, y, k));
    m.forEach((v)=>{
        if (v === 1) {
            throw new TypeError("no");
        }
        console.log(v[0]);
    });
}
const checked = (n)=>{
    if (n > 1) {
        throw new RangeError("above " + n);
    }
    return n;
};
const u = [
    1
];
console.log(u.concat([
    4
]), u.concat(), u.concat([
    4
], 5, [
    [
        6
    ]
], "s", [], null));
console.log(u.concat(u.concat([
    2,
    3
])).length, checked(1));
const texts = [
    "a"
];
const mixed = [
    undefined,
    {
        n: 1
    }
];
console.log(texts.concat(mixed, texts), mixed.concat(texts)[1].n);
console.log(u.join("-"), String(u.concat([
    [
        2,
        3
    ]
])), u.concat([
    undefined,
    null
]).length);
try {
    checked(2);
} catch (e) {
    console.log(e.message, u.concat([
        7
    ]));
}
