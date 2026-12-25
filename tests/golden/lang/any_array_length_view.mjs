class Row {
    id;
    constructor(id){
        this.id = id;
    }
}
const xs = [
    "a",
    "b",
    "c"
];
const view = xs;
xs.push("d");
console.log(view.length, xs.length, xs.tag);
view.length = 2;
view.length--;
console.log(xs.length, xs, view === xs, view === xs);
const rows = [
    new Row(1),
    new Row(2),
    new Row(3)
];
const cut = rows;
cut.length = 1;
rows.push(new Row(9));
console.log(rows.length, cut.length, rows[1].id);
function limit(l, n) {
    if (l.length > n) {
        l.length = n;
    }
}
const names = [
    "x",
    "y",
    "z"
];
limit(names, 2);
console.log(names.join());
const nested = {
    items: [
        [
            1,
            2
        ],
        [
            3
        ]
    ]
};
const inner = nested.items[0];
nested.items[0].push(7);
console.log(inner.length);
inner.length = 0;
console.log(JSON.stringify(nested));
function hasLength(x) {
    return typeof x === "object" && x !== null && "length" in x;
}
const found = [
    5,
    6
];
if (hasLength(found)) {
    found.length = 1;
    console.log(found.length, found);
}
const mixed = [
    [
        1,
        2
    ],
    [
        1,
        "x"
    ],
    {
        length: 9,
        q: 1
    }
];
console.log(mixed.map((m)=>m.length).join());
class Holder {
    held;
    constructor(held){
        this.held = held;
    }
}
const holder = new Holder(xs);
xs.push("e", "f");
console.log(holder.held.length, JSON.stringify(holder.held));
async function later(l) {
    await null;
    return l.length;
}
later(xs).then((n)=>console.log(n));
xs.push("g");
