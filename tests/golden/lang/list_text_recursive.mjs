class Prim {
    n;
    constructor(n = 1){
        this.n = n;
    }
    [Symbol.toPrimitive](hint) {
        return "P" + this.n + hint[0];
    }
}
const cs = [
    "a",
    [
        "b",
        new Prim(2)
    ],
    new Prim()
];
console.log(cs.join(), String(cs), `${cs}`, "" + cs, cs.join("-"));
const one = cs;
console.log(`${one}`, "" + one);
const two = new Prim(5);
console.log(`${two}`, "" + two);
const v = [
    1,
    null,
    [
        "x",
        [
            new Prim(3)
        ]
    ]
];
console.log(`${v}`, String(v));
const vs = [
    v,
    null,
    2
];
console.log(vs.join("|"));
const l = ()=>[
        new Prim(7),
        "z"
    ];
const l2 = ()=>[
        l(),
        l()
    ];
const l4 = ()=>[
        l2(),
        l2()
    ];
const l8 = [
    l4(),
    l4()
];
console.log(`${l8}`, String(l8));
const deep = [
    [
        [
            [
                [
                    new Prim(8)
                ],
                []
            ]
        ]
    ],
    []
];
console.log(deep.join(";"));
const ab = [
    "q",
    [
        1,
        [
            "r",
            new Prim(9)
        ]
    ]
];
console.log(ab.join());
const none = [
    "a",
    1,
    2.5
];
const some = [
    "a",
    1,
    new Prim(4)
];
const empty = [];
console.log(none.join(), none.join("--"), some.join(), empty.join() + "!", `${none}${some}`);
const nu = [
    null,
    "s",
    undefined,
    3
];
console.log(nu.join());
nu.push(new Prim(6));
console.log(nu.join(), `${nu}`);
let u = "s";
const swap = ()=>{
    u = 4;
    return "";
};
console.log(`${u}${swap()}${u}`);
u = new Prim(1);
console.log(`${u}` + u);
class T {
    [Symbol.toPrimitive]() {
        u = "gone";
        ns.length = 0;
        return "T";
    }
}
let ns = [
    new T(),
    "k"
];
console.log(ns.join());
let w = new T();
console.log(`${w}`, u);
class Bad {
    [Symbol.toPrimitive]() {
        throw new Error("bad");
    }
}
const bs = [
    "x",
    new Bad()
];
try {
    console.log(bs.join());
} catch (e) {
    console.log("caught", e.message);
}
const rs = [
    "x",
    new Bad()
];
try {
    console.log(rs.join());
} catch (e) {
    console.log("caught", e.message);
}
const f = async (x)=>x.join("+");
console.log(await f([
    1,
    "b",
    2
]));
