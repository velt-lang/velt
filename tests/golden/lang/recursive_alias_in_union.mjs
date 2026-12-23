// Node twin of recursive_alias_in_union.velt.
const t = [
    "s",
    1,
    [
        "q",
        2,
        []
    ]
];
const r0 = {
    a: "s",
    b: 1,
    c: {
        d: 2,
        e: "f"
    }
};
const n = [
    "a",
    null,
    1,
    [
        null,
        2
    ]
];
const u = [
    true,
    "u",
    [
        false,
        [
            "v"
        ]
    ]
];
const same = [
    "a",
    1,
    [
        "b",
        [
            2
        ]
    ]
];
const deep = [
    1,
    [
        true,
        "d",
        [
            2,
            [
                "e"
            ]
        ]
    ]
];
console.log(JSON.stringify([
    t,
    n
]), JSON.stringify(r0));
console.log(JSON.stringify(u), JSON.stringify(same), JSON.stringify(deep));
function sum(x) {
    if (typeof x === "number") {
        return x;
    }
    if (typeof x === "string") {
        return x.length;
    }
    return x.map(sum).reduce((a, b)=>a + b, 0);
}
console.log(sum(t), sum("abc"), sum(4));
if (typeof t !== "string") {
    const e = t[2];
    if (typeof e !== "string" && typeof e !== "number") {
        console.log(e.length, e[0]);
    }
}
const f = (x)=>typeof x === "number" ? x + 1 : "text";
if (typeof f !== "string") {
    const [a, b] = [
        f(1),
        f("a")
    ];
    console.log(typeof a === "number" ? a : "?", typeof b === "string" ? b : "?");
}
const x = {
    v: "a",
    r: "a",
    n: "a",
    u: "a",
    k: 1
};
const view = x;
view["v"] = [
    "s"
];
view["r"] = {
    a: 1,
    b: {
        c: "d"
    }
};
view["n"] = [
    null,
    [
        "x",
        3
    ]
];
view["u"] = [
    true,
    [
        "y"
    ]
];
view["k"] = 5;
console.log(JSON.stringify(x));
class Box {
    v = "a";
}
const box = new Box();
const any = box;
any.v = [
    "s",
    1,
    [
        "q"
    ]
];
console.log(JSON.stringify(box));
any.v = "z";
console.log(box.v);
const ab = [
    "a",
    1,
    [
        "b"
    ],
    [
        "c",
        2,
        [
            3
        ]
    ]
];
console.log(ab);
const p = [
    1,
    true,
    [
        false,
        [
            2
        ],
        "b"
    ]
];
console.log(JSON.stringify(p));
const g = {
    a: "s",
    c: {
        e: "t",
        n: 1
    },
    d: [
        "u",
        [
            1,
            2
        ]
    ]
};
console.log(JSON.stringify(g));
const w = [
    "a",
    [
        "b"
    ],
    {
        o: [
            "c"
        ]
    },
    {
        o: null
    }
];
console.log(JSON.stringify(w));
const bits = [
    1,
    {
        a: 0,
        b: [
            1,
            0
        ]
    }
];
const again = bits;
console.log(JSON.stringify(again));
const m = [
    1,
    [
        "a",
        true,
        null,
        [
            2
        ]
    ],
    "z"
];
const n2 = [
    "s",
    null,
    [
        true
    ]
];
console.log(JSON.stringify([
    m,
    n2
]));
