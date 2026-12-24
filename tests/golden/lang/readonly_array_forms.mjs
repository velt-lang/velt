// The Node twin of readonly_array_forms.velt: the same program without types.
class Mem {
    items;
    constructor(items){
        this.items = items;
    }
    find(k) {
        return k === "" ? "nothing" : this.items;
    }
    async later() {
        return this.items.length > 1 ? this.items : 7;
    }
    all() {
        return [
            this.items,
            "end"
        ];
    }
    count(x) {
        return typeof x === "string" ? 0 : x.length;
    }
}
class Source {
    show() {
        const p = this.part();
        return typeof p === "number" ? `n${p}` : p.join("+");
    }
}
class Words extends Source {
    part() {
        return [
            "some longer words",
            "b"
        ];
    }
}
class More extends Words {
    part() {
        const p = super.part();
        return typeof p === "number" ? p : [
            ...p,
            "c"
        ];
    }
}
class Table {
    cells;
    constructor(cells){
        this.cells = cells;
    }
    *rows() {
        yield this.cells;
        yield [
            this.cells[0]
        ];
    }
    *mixed() {
        yield "head";
        yield this.cells;
    }
    *[Symbol.iterator]() {
        yield [
            ...this.cells
        ];
    }
}
class Slow {
    async *parts() {
        yield [
            0
        ];
    }
}
class Slower extends Slow {
    async *parts() {
        yield [
            7
        ];
        yield [
            8,
            9
        ];
    }
}
function* pairs() {
    yield [
        1,
        2
    ];
    yield [
        3
    ];
}
function total(it) {
    let n = 0;
    for (const x of it){
        n += x.length;
    }
    return n;
}
class Live {
    xs = [
        1
    ];
    get list() {
        return this.xs;
    }
    get names() {
        return this.xs.length > 1 ? [
            "a longer name"
        ] : null;
    }
    get either() {
        return "either";
    }
    add() {
        this.xs.push(9);
    }
}
class Both {
    first = [
        "f"
    ];
    held = [
        "m"
    ];
    items() {
        return this.held;
    }
    put(x) {
        return x.length;
    }
}
function read(r) {
    return r.items().join() + r.put([
        "a",
        "b"
    ]) + r.first.join();
}
async function main() {
    const s = new Mem([
        1,
        2
    ]);
    console.log(s.find("k"), s.find(""), s.all(), s.count([
        1,
        2,
        3
    ]), s.count("x"));
    console.log(await s.later(), await new Mem([
        "one"
    ]).later());
    const sources = [
        new Words(),
        new More()
    ];
    console.log(sources.map((x)=>x.show()));
    const t = new Table([
        "a text of some length",
        "b"
    ]);
    for (const r of t.rows()){
        console.log(r.length, r);
    }
    for (const m of t.mixed()){
        console.log(typeof m === "string" ? m : m.join());
    }
    for (const r of t){
        console.log(r);
    }
    const slow = new Slower();
    for await (const p of slow.parts()){
        console.log(p);
    }
    const g = pairs();
    console.log(total(g), total(pairs()), total([
        [
            1
        ],
        [
            2,
            3
        ]
    ]), total(new Set([
        [
            1
        ]
    ])));
    const live = new Live();
    const v = live;
    console.log(v.list, v.names, v.either);
    v.add();
    console.log(v.list, v.names, v.list === live.list);
    const w = new Both();
    const r = w;
    w.items().push("w");
    console.log(r.items(), read(w), read(r), r.items() === w.items());
    const o = {
        pts: [
            1,
            2
        ]
    };
    const seen = o;
    console.log(seen.pts);
    const byName = new Map([
        [
            "a",
            [
                1
            ]
        ]
    ]);
    const shown = byName;
    console.log(shown);
}
main();
