// The Node twin of readonly_array_objects.velt: the same program without types.
class Bad extends Error {
    constructor(n){
        super("bad " + n);
    }
}
function use(s) {
    try {
        return "r" + s.run(s.xs.length);
    } catch (e) {
        return e instanceof Bad ? e.message : "other";
    }
}
function count(s) {
    return s === undefined ? 0 : s.run(0) + s.xs.length;
}
const twice = {
    run: (n)=>n * 2,
    xs: [
        1,
        2
    ]
};
const fails = {
    run: (n)=>{
        if (n > 0) {
            throw new Bad(n);
        }
        return n;
    },
    xs: [
        1
    ],
    name: "a longer name"
};
console.log(use(twice), use(fails), use({
    run: ()=>1,
    xs: []
}), count(twice), count(undefined));
const shown = fails;
fails.xs.push(5);
console.log(shown.xs, shown.xs === fails.xs, shown.name);
try {
    shown.run(3);
} catch (e) {
    console.log(e.message);
}
const all = [
    twice,
    fails
];
console.log(all.map((s)=>use(s)).join());
const byName = new Map([
    [
        "t",
        twice
    ]
]);
console.log(count(byName.get("t")), count(byName.get("u")));
const row = {
    cells: [
        "a cell with text"
    ],
    rest: [
        [
            1
        ],
        [
            2,
            3
        ]
    ]
};
const seenRow = row;
row.cells.push("b");
console.log(seenRow.cells, seenRow.rest);
function menu(p) {
    p.onPick("picked of " + p.items.length);
    let out = "";
    for (const i of p.items){
        out += (p.render?.(i) ?? i) + "|";
    }
    return out;
}
const got = [];
const items = [
    "one longer text",
    "two"
];
const onPick = (s)=>{
    got.push(s);
};
console.log(menu({
    items,
    onPick,
    render: (s)=>s.toUpperCase()
}), got);
const plain = {
    items,
    onPick
};
console.log(menu(plain), got.length);
async function main() {
    const ops = {
        load: async ()=>[
                4
            ],
        tags: null
    };
    const seen = ops;
    console.log(await seen.load(), seen.tags);
}
main();
