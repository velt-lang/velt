function bang(m, k) {
    return m.get(k);
}
function first(xs) {
    return xs.at(0);
}
function opt(v) {
    return v;
}
function nullable(v) {
    return v;
}
function both(v) {
    return v;
}
const mu = new Map([
    [
        "a",
        undefined
    ],
    [
        "b",
        null
    ],
    [
        "c",
        3
    ]
]);
console.log(bang(mu, "a"), bang(mu, "b"), bang(mu, "c"), bang(mu, "z"));
const ma = new Map([
    [
        "a",
        undefined
    ],
    [
        "c",
        {
            x: 1
        }
    ]
]);
console.log(bang(ma, "a"), bang(ma, "c"), bang(ma, "z"));
const mn = new Map([
    [
        "a",
        null
    ],
    [
        "b",
        "s"
    ]
]);
console.log(bang(mn, "a"), bang(mn, "b"));
const mo = new Map([
    [
        "a",
        undefined
    ],
    [
        "b",
        2
    ]
]);
console.log(bang(mo, "a"), bang(mo, "b"), bang(mo, "z"));
const shapes = new Map([
    [
        "a",
        {
            n: 1
        }
    ],
    [
        "b",
        undefined
    ]
]);
console.log(bang(shapes, "a"), bang(shapes, "b"));
const lists = new Map([
    [
        "a",
        [
            1,
            "x"
        ]
    ]
]);
console.log(bang(lists, "a"), first([
    [
        2
    ]
]), first([
    4
]), first([
    "a"
]));
console.log(first([]), first([
    undefined,
    1
]), first([
    null
]));
console.log(opt(), opt(5), opt(), opt("q"));
console.log(nullable(null), nullable(null), nullable(null), nullable(3));
console.log(both(null), both(), both("v"), both(2));
class Cell {
    v;
    constructor(v){
        if (v !== undefined) {
            this.v = v;
        }
    }
    force() {
        return this.v;
    }
    async later() {
        await null;
        return this.v;
    }
}
console.log(new Cell("z").force(), new Cell().force(), new Cell("k").force());
class Store {
    items = new Map();
    set(k, v) {
        this.items.set(k, v);
        return this;
    }
    *all(ks) {
        for (const k of ks){
            yield this.items.get(k);
        }
    }
    each(ks, f) {
        ks.forEach((k)=>f(this.items.get(k)));
    }
}
const store = new Store().set("a", 1).set("u", undefined).set("n", null).set("o", {
    p: [
        1
    ]
});
console.log([
    ...store.all([
        "a",
        "u",
        "z",
        "n"
    ])
]);
store.each([
    "o",
    "z"
], (v)=>console.log(typeof v, v));
console.log([
    ...new Store().set("a", "s").all([
        "a"
    ])
]);
async function main() {
    console.log(await new Cell().later(), await new Cell(1).later());
}
main();
