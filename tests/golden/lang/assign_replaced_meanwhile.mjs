// What an assignment writes into and gives is fixed before its value runs, also where that is a
// `yield`, whose caller puts other objects in place, where the target is a tuple's element, and
// where it is a member of a record's entry read by its name (#5549).

class Rows {
    text = [
        "a",
        "b"
    ];
    nums = [
        1,
        2
    ];
    item = {
        n: 1,
        s: "x"
    };
    grid = [
        [
            1,
            2
        ]
    ];
    replace() {
        this.text = [
            "R",
            "R"
        ];
        this.nums = [
            7,
            7
        ];
        this.item = {
            n: 50,
            s: "R"
        };
        this.grid = [
            [
                9,
                9
            ]
        ];
    }
}
function each(what, run) {
    const r = new Rows();
    const old = [
        r.text,
        r.nums,
        r.item,
        r.grid
    ];
    const it = run(r);
    it.next();
    r.replace();
    const given = it.next(1).value;
    console.log(what, given, JSON.stringify(old), JSON.stringify([
        r.text[1],
        r.nums[1],
        r.item.n
    ]));
}
each("text +=", function*(r) {
    r.text[1] += "e" + (yield "");
});
each("nums =", function*(r) {
    r.nums[0] = yield "";
});
each("nums index", function*(r) {
    r.nums[yield ""] |= 8;
});
each("nums ++", function*(r) {
    r.nums[yield ""]++;
});
each("item +=", function*(r) {
    r.item.n += yield "";
});
each("item s", function*(r) {
    r.item.s = "e" + (yield "");
});
each("grid value", function*(r) {
    const v = r.grid[0][1] += yield "";
    yield `${v}`;
});
let pair = [
    1,
    "a"
];
class Holder {
    pair = [
        1,
        "a"
    ];
}
const h = new Holder();
const text = ()=>{
    pair = [
        9,
        "z"
    ];
    h.pair = [
        9,
        "z"
    ];
    return "q";
};
const num = ()=>{
    text();
    return 5;
};
const reset = ()=>{
    pair = [
        1,
        "a"
    ];
    h.pair = [
        1,
        "a"
    ];
};
console.log(pair[1] = text(), h.pair[1] = text());
reset();
console.log(pair[1] += text(), pair[0] -= num());
reset();
console.log(h.pair[0] &&= num(), pair[0] |= num());
reset();
pair[0] = 0;
console.log(pair[0] ||= num(), h.pair[1] ||= text());
const points = [
    [
        1,
        "p"
    ]
];
const second = points[0];
const moved = ()=>{
    points[0] = [
        7,
        "m"
    ];
    return 5;
};
console.log(points[0][0] = moved(), second.join(), points[0].join());
let named = [
    1,
    2
];
const name = named;
const renamed = ()=>{
    named = [
        8,
        9
    ];
    return 4;
};
console.log(named[1] += renamed(), name, named, named[0] ||= 3);
const table = {
    x: [
        1,
        "a"
    ]
};
const heldEntry = table["x"];
const replaceEntry = ()=>{
    table["x"] = [
        7,
        "z"
    ];
    return 5;
};
console.log(table["x"][0] = replaceEntry(), heldEntry, table);
class PairHolder {
    pair = [
        1,
        "h"
    ];
    swap() {
        this.pair = [
            8,
            "s"
        ];
        return 3;
    }
}
const throughHeld = (h)=>{
    const before = h.pair;
    console.log(h.pair[0] += h.swap(), before, h.pair);
};
throughHeld(new PairHolder());
const entry = (a)=>({
        a,
        n: null,
        o: {
            b: a
        }
    });
let record = {
    x: entry(1)
};
const first = record;
const other = ()=>{
    record = {
        x: entry(40)
    };
    return 2;
};
const same = ()=>{
    record.x = entry(60);
    return 3;
};
console.log(record.x.a = other(), JSON.stringify(first), JSON.stringify(record));
console.log(record.x.a += same(), record.x.n ??= other(), record.x.o.b = same());
console.log(JSON.stringify(record));
