// Node twin of any_array_pattern_iterates.velt.
class Name {
    text;
    constructor(text){
        this.text = text;
    }
}
class Counter {
    n = 0;
    closed = 0;
    [Symbol.iterator]() {
        const me = this;
        return {
            next () {
                return {
                    done: me.n > 5,
                    value: me.n++
                };
            },
            return () {
                me.closed++;
                return {
                    done: true,
                    value: undefined
                };
            }
        };
    }
}
const set = new Set([
    5,
    6
]);
const [a, b, none] = set;
console.log(a, b, none);
const text = "h😀y";
const [c, d, e, f = "default"] = text;
console.log(c, d, e, f);
function joined([x, y]) {
    return `${x}|${y}`;
}
console.log(joined("😀z"), joined(new Set([
    1,
    2
])), joined([
    3,
    4
]), joined(new Map([
    [
        1,
        2
    ]
])));
const concat = ([x, y])=>x + y;
console.log(concat("xy"));
const map = new Map([
    [
        "k",
        1
    ],
    [
        "l",
        2
    ]
]);
const [[k, v], [k2]] = map;
console.log(k, v, k2);
const keys = map.keys();
const [k3] = keys;
const [k4, k5 = "none"] = keys;
console.log(k3, k4, k5);
const doubled = new Map([
    [
        1,
        2
    ],
    [
        3,
        4
    ],
    [
        5,
        6
    ]
]).keys().map((x)=>x * 2);
const [m1, m2] = doubled;
console.log(m1, m2, doubled.next().done);
const names = new Map([
    [
        "a",
        new Name("n")
    ]
]);
const [[, name]] = names;
console.log(name.text);
const nested = {
    p: "x",
    z: new Set([
        1,
        2
    ]),
    q: [
        new Map([
            [
                1,
                2
            ]
        ])
    ]
};
const { p: [p0, p1 = 9], z: [, z1], q: [[[q0, q1]]] } = nested;
console.log(p0, p1, z1, q0, q1);
let x;
let y;
[x, y] = set;
[x, y] = [
    y,
    x
];
console.log(x, y);
const counter = new Counter();
const iterable = counter;
const [i0, , i2] = iterable;
console.log(i0, i2, counter.n, counter.closed);
const bytes = new Uint8Array([
    7,
    8
]);
const [b0, b1] = bytes;
console.log(b0, b1);
for (const bad of [
    null,
    undefined,
    5,
    true,
    {},
    {
        length: 2,
        0: "x"
    },
    new Name("n"),
    ()=>1
]){
    try {
        const [first] = bad;
        console.log("not thrown", first);
    } catch (e) {
        console.log(e instanceof TypeError);
    }
}
try {
    [x] = null;
} catch (e) {
    console.log(e instanceof TypeError, x);
}
