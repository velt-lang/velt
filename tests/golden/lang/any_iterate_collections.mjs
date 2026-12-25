// Node twin of any_iterate_collections.velt.
function each(x) {
    for (const v of x){
        console.log(v);
    }
}
each("a😀b");
each("");
each(new Map([
    [
        "a",
        1
    ],
    [
        "b",
        2
    ]
]));
each(new Map([
    [
        1,
        {
            n: 1
        }
    ]
]));
each(new Set([
    3,
    "x"
]));
each(new Map());
const s = "abc";
const m = new Map([
    [
        "a",
        1
    ],
    [
        "b",
        2
    ]
]);
const set = new Set([
    1,
    2,
    1
]);
console.log([
    ...s
], [
    0,
    ...set,
    9
], [
    ...m
], [
    ...m,
    ...s
].length, [
    ...new Set("aab")
]);
console.log(Math.max(...set), [
    ...""
].length);
for (const [k, v] of m){
    console.log(k + v);
}
const o = {
    tags: new Set([
        "t1",
        "t2"
    ]),
    name: "hé"
};
let all = "";
for (const t of o.tags){
    all += t;
}
for (const c of o.name){
    all += "." + c;
}
console.log(all);
const live = new Map([
    [
        1,
        "one"
    ],
    [
        2,
        "two"
    ]
]);
for (const [k] of live){
    console.log(k);
    if (k === 1) {
        live.delete(2);
        live.set(3, "three");
    }
}
const grows = new Set([
    1
]);
for (const v of grows){
    if (v < 4) {
        grows.add(v + 1);
    }
}
console.log(grows.size);
for (const v of set){
    console.log(v);
    break;
}
console.log([
    ...set
].length);
const rows = new Map([
    [
        "r",
        {
            n: 1
        }
    ]
]);
for (const [, row] of rows){
    row.n++;
}
const kept = new Set([
    {
        n: 5
    }
]);
for (const row of kept){
    row.n++;
}
console.log(rows.get("r").n, [
    ...kept
][0].n);
const u = new Map([
    [
        "k",
        1
    ]
]);
if (u instanceof Map) {
    for (const [k, v] of u){
        console.log(k, v);
    }
}
outer: for (const a of s){
    for (const b of set){
        if (b === 2) {
            continue outer;
        }
        console.log(a, b);
    }
}
