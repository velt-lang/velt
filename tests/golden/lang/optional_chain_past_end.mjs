class Box {
    items;
    constructor(items){
        this.items = items;
    }
    at(i) {
        return this.items?.[i];
    }
}
function first(xs) {
    return xs?.[0];
}
function show(u, i) {
    const tag = u?.tags?.[i];
    const score = u?.scores[i];
    const cell = u?.rows?.[i]?.[1];
    const parts = [
        tag?.label ?? "no tag",
        u?.tags?.[i]?.label.toUpperCase() ?? "none",
        score === undefined ? "no score" : score.toFixed(1),
        cell ?? "no cell",
        (u?.scores?.[i] ?? -1) + 1,
        u?.pair?.[i + 1] ?? "short"
    ];
    if (u?.scores[i]) {
        parts.push("some");
    }
    return parts.join(", ");
}
function nullable(u, i) {
    const m = u.mixed?.[i];
    return m === undefined ? "undefined" : m === null ? "null" : m;
}
const full = {
    name: "full",
    tags: [
        {
            label: "a"
        }
    ],
    scores: [
        4
    ],
    rows: [
        [
            "x",
            "y"
        ],
        [
            "z"
        ]
    ],
    mixed: [
        "m",
        null
    ],
    pair: [
        "p",
        7
    ]
};
const empty = {
    name: "empty",
    tags: [],
    scores: [],
    rows: [],
    mixed: [],
    pair: [
        "q"
    ]
};
const bare = {
    name: "bare",
    scores: []
};
for (const u of [
    full,
    empty,
    bare,
    undefined
]){
    console.log(show(u, 0));
    console.log(show(u, 1));
}
console.log(first([
    3
]), first([]), first(null), first(undefined));
console.log(nullable(full, 0), nullable(full, 1), nullable(full, 2), nullable(bare, 0));
console.log(new Box([
    "i"
]).at(0), new Box([
    "i"
]).at(1), new Box(null).at(0));
const words = first([
    1
]) === 1 ? [
    "one"
] : undefined;
let i = 0;
let all = "";
let w;
while((w = words?.[i++]) !== undefined){
    all += w;
}
console.log(all, i, words?.[-1], words?.[0.5]);
