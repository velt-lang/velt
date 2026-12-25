// Node twin of empty_branch_first.velt.
function part() {
    return [
        1,
        2
    ];
}
function all(more) {
    return [
        ...part(),
        ...more ? [] : [
            ...part(),
            ...part()
        ]
    ];
}
console.log(all(false).length, all(true).length);
function items() {
    return [
        {
            id: 1,
            tags: [
                "a"
            ]
        }
    ];
}
function length(xs) {
    return xs.length;
}
for (const c of [
    true,
    false
]){
    const spread = [
        0,
        ...c ? [] : [
            1,
            2
        ]
    ];
    const local = c ? [] : [
        "x"
    ];
    local.push("y");
    const nested = c ? [] : c ? [] : items();
    const both = c ? c ? [] : [] : [
        1.5
    ];
    const deep = c ? [] : [
        [
            1
        ],
        []
    ];
    const pairs = c ? [] : [
        ...new Map([
            [
                "k",
                1
            ]
        ])
    ];
    const called = (c ? [] : items()).map((i)=>i.id + 1);
    const passed = length(c ? [] : items());
    const nullable = c ? [] : c === false ? items() : null;
    const field = {
        list: c ? [] : items(),
        n: 1
    };
    console.log(spread, local, nested.length, both, deep, pairs, called, passed);
    console.log(nullable === null ? "null" : nullable.length, field.list.map((i)=>i.tags.join()));
    for (const i of c ? [] : items()){
        console.log("item", i.id, i.tags);
    }
}
const flag = args0() > 1;
function args0() {
    return [
        1,
        2
    ].length;
}
const nest = !flag ? [
    []
] : [
    [
        1
    ],
    []
];
const made = flag ? [] : [
    1,
    2
].map((x)=>({
        x
    }));
made.push({
    x: 9
});
const get = ()=>!flag ? [] : items();
const field = {
    v: !flag ? [] : [
        1.5
    ]
};
console.log(nest, made, get()[0].tags, field.v, new Set(!flag ? [] : [
    "a",
    "b"
]).size);
const args = process.argv.length > 99 ? [] : [
    "--flag",
    "v"
];
console.log([
    "run",
    ...args
].join(" "), args.includes("v"));
