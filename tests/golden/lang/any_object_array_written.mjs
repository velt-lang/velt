// Node twin of any_object_array_written.velt: prints its .out.

function bump(r) {
    r.n += 1;
    r.list.push(3);
}
function make() {
    return {
        items: [
            1
        ],
        meta: {
            ids: [
                1
            ]
        }
    };
}
class Box {
    held = {
        tags: [
            "a"
        ],
        n: 1
    };
    add(x) {
        this.held.tags.push(x);
    }
}
const o = {
    list: [
        1,
        2
    ],
    kept: [
        7,
        8
    ]
};
o.list.push("x", null);
o.list.unshift(true);
o.list.splice(1, 1, "s", 2.5);
o.list[0] = {
    a: 1
};
console.log(JSON.stringify(o));
const nested = {
    a: {
        b: {
            list: [
                1,
                2,
                3
            ]
        }
    },
    m: [
        [
            1
        ],
        [
            2
        ]
    ]
};
nested.a.b.list.fill("z", 1);
nested.a.b.list[3] = false;
nested.m[0].push("q");
nested.m[1][0] = "r";
console.log(JSON.stringify(nested));
const rows = {
    rows: [
        {
            cells: [
                1
            ]
        },
        {
            cells: [
                2
            ]
        }
    ]
};
rows.rows[1].cells.push("c");
const plain = [
    {
        cells: [
            1
        ]
    }
];
plain[0].cells.push("d");
console.log(JSON.stringify(rows), JSON.stringify(plain));
const made = make();
made.items.push("a");
made["meta"]["ids"][0] = "b";
const box = new Box();
box.add(1);
const u = {
    tags: [
        "a"
    ]
};
u.tags.push(4);
const spread = {
    ...made,
    items: [
        4,
        ...made.items
    ]
};
spread.items.push(null);
console.log(JSON.stringify([
    made,
    box.held,
    u,
    spread
]));
const one = {
    list: [
        1,
        2
    ],
    n: 1
};
bump(one);
const row = one;
row.n++;
row.list.push(4);
one.list[0] = 5;
let sum = 0;
for (const x of row.list)sum += x;
console.log(one.n, one.list.length, sum, row === one);
row.list = [
    7,
    8
];
one.list.push(9);
console.log(JSON.stringify(one), row.list.length);
const empty = {
    items: [],
    n: 1
};
empty.items.push(1, "2");
empty.items.unshift(null);
empty.items.fill(0, -1);
console.log(JSON.stringify(empty));
const long = {
    digits: [
        1,
        2,
        3,
        4,
        5,
        6,
        7,
        8,
        9,
        10,
        11,
        12,
        13,
        14,
        15,
        16,
        17
    ]
};
long.digits.push("x");
long["digits"][0] = false;
console.log(long.digits.length, long.digits[0], long.digits[17]);
