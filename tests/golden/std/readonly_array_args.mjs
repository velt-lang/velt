// The Node twin of readonly_array_args.velt: the same program without types.
const xs = [
    1,
    2,
    2
];
const words = [
    "a longer word",
    "b"
];
const pairs = [
    [
        "a",
        1
    ],
    [
        "b",
        2
    ]
];
const rows = [
    [
        1
    ],
    [
        2,
        3
    ]
];
console.log(new Set(xs).size, new Set(words).has("b"), new Set(rows).size);
const m = new Map(pairs);
console.log(m.get("b"), new Map(pairs).size, m);
console.log([
    9
].concat(xs), xs.concat(xs), xs.concat([
    5
]), words.concat(words));
console.log(xs.reduce((p, c)=>p.concat([
        c
    ]), []));
console.log(Object.fromEntries(pairs));
console.log(rows.flat(), rows.flatMap((x)=>x), [
    [
        1
    ],
    [
        2
    ]
].flatMap(()=>xs), rows.join("|"));
console.log(xs.flatMap((x)=>x > 1 ? [
        x,
        x
    ] : x));
console.log(new Float64Array(xs), Uint8Array.from(xs), Uint8Array.from(xs, (x)=>x * 2), Int32Array.of(...xs));
const bytes = new Uint8Array(4);
bytes.set(xs, 1);
console.log(bytes, new Uint8Array(new Set(xs).size));
function collect(given) {
    return [
        ...given
    ];
}
console.log(collect(xs), collect(rows), Array.from(xs), Array.from(new Set(words)));
class Tags {
    all;
    constructor(given){
        this.all = new Set(given);
    }
}
console.log(new Tags(words).all.has("b"));
async function main() {
    const wait = async (n)=>{
        await Promise.resolve();
        return n;
    };
    const ps = [
        wait(1),
        wait(2)
    ];
    console.log(await Promise.all(ps), await Promise.race(ps), await Promise.any(ps));
    console.log((await Promise.allSettled(ps)).map((r)=>r.status));
    console.log(await Promise.all(xs.map((x)=>wait(x))));
}
main();
