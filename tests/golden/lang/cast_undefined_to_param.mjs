function first(xs) {
    return xs.at(0);
}
function get(m, k) {
    return m.get(k);
}
function bang(m, k) {
    return m.get(k);
}
function opt(v) {
    return v;
}
class Cell {
    v;
    constructor(v){
        if (v !== undefined) {
            this.v = v;
        }
    }
    get() {
        return this.v;
    }
    force() {
        return this.v;
    }
}
console.log(first([]), first([]), first([]), first([
    4
]), first([
    "a"
]), first([
    undefined,
    1
]));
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
console.log(get(mu, "a"), get(mu, "b"), get(mu, "c"), get(mu, "z"));
console.log(bang(mu, "a"), bang(mu, "b"), bang(mu, "c"));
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
console.log(get(ma, "a"), get(ma, "c"), get(ma, "z"), bang(ma, "a"), bang(ma, "c"));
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
console.log(get(mn, "a"), get(mn, "b"), bang(mn, "a"), bang(mn, "b"));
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
console.log(get(mo, "a"), get(mo, "b"), get(mo, "z"), bang(mo, "a"), bang(mo, "b"));
console.log(opt(), opt(5), opt(), opt("q"));
console.log(new Cell().get(), new Cell(1).get(), new Cell("z").force(), new Cell("k").get());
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
console.log(get(shapes, "a"), get(shapes, "b"), get(shapes, "z"), bang(shapes, "b"));
const lists = new Map([
    [
        "a",
        [
            1,
            "x"
        ]
    ]
]);
console.log(get(lists, "a"), bang(lists, "a"), first([
    [
        2
    ]
]));
class Store {
    items = new Map();
    set(k, v) {
        this.items.set(k, v);
        return this;
    }
    read(k) {
        return this.items.get(k);
    }
    async later(k) {
        await null;
        return this.items.get(k);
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
console.log(store.read("a"), store.read("u"), store.read("n"), store.read("o"), store.read("z"));
console.log([
    ...store.all([
        "a",
        "z",
        "n"
    ])
]);
store.each([
    "o",
    "z"
], (v)=>console.log(typeof v, v));
const names = new Store().set("a", "s");
console.log(names.read("a"), [
    ...names.all([
        "a"
    ])
]);
function nullable(v) {
    return v;
}
console.log(nullable(null), nullable(null), nullable(null), nullable(3));
function both(v) {
    return v;
}
console.log(both(null), both(undefined), both(4), both("q"));
function bangs(v) {
    return v;
}
console.log(bangs(null), bangs(), bangs("v"), bangs(2));
async function main() {
    console.log(await store.later("u"), await store.later("n"), await store.later("z"), await names.later("a"));
}
main();
