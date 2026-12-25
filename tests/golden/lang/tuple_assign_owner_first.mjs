// Node twin of tuple_assign_owner_first.velt.
let l0 = [
    1,
    "a",
    0
];
const h0 = ()=>{
    l0 = [
        2,
        "z",
        0
    ];
    return "q";
};
l0[1] = h0();
console.log("let", l0[0], l0[1]);
function local1() {
    let t = [
        1,
        "a",
        ""
    ];
    const r = ()=>{
        t = [
            2,
            "z",
            ""
        ];
        return "q";
    };
    t[1] = r();
    console.log("captured", t);
    t[1] += r();
    console.log("op", t);
}
local1();
class C2 {
    t = [
        1,
        "a",
        true
    ];
    h() {
        this.t = [
            2,
            "z",
            true
        ];
        return "q";
    }
    n() {
        this.t = [
            5,
            "n",
            true
        ];
        return 7;
    }
    go() {
        this.t[1] = this.h();
        console.log("field", this.t);
        this.t[0] += this.n();
        console.log("field op", this.t);
    }
}
new C2().go();
const xs3 = [
    [
        1,
        "a",
        0,
        0
    ],
    [
        3,
        "c",
        0,
        0
    ]
];
const hx3 = ()=>{
    xs3[0] = [
        2,
        "z",
        0,
        0
    ];
    return "q";
};
xs3[0][1] = hx3();
console.log("element", xs3);
let n4 = [
    5,
    6,
    0,
    ""
];
const hn4 = ()=>{
    n4 = [
        5,
        6,
        0,
        ""
    ];
    return 5;
};
n4[1] += hn4();
console.log("plus", n4);
n4[0] -= hn4();
console.log("minus", n4);
n4[0] *= hn4();
console.log("mul", n4);
let q = [
    null,
    "a"
];
const hq5 = ()=>{
    q = [
        null,
        "b"
    ];
    return 4;
};
q[0] ??= hq5();
console.log("nullish", q);
let z = [
    0,
    ""
];
const hz6 = ()=>{
    z = [
        0,
        "r"
    ];
    return 3;
};
const hs6 = ()=>{
    z = [
        9,
        ""
    ];
    return "s";
};
z[0] ||= hz6();
console.log("or", z);
z = [
    1,
    "x"
];
z[0] &&= hz6();
console.log("and", z);
z = [
    1,
    ""
];
z[1] ||= hs6();
console.log("or2", z);
async function am7() {
    let t = [
        1,
        "a",
        "",
        ""
    ];
    const r = async ()=>{
        t = [
            2,
            "z",
            "",
            ""
        ];
        return "q";
    };
    t[1] = await r();
    console.log("await", t);
    t[1] += await r();
    console.log("await op", t);
}
await am7();
class D8 {
    t = [
        1,
        "a",
        "",
        true
    ];
    async h() {
        await null;
        this.t = [
            2,
            "z",
            "",
            true
        ];
        return "q";
    }
    async go() {
        this.t[1] = await this.h();
        console.log("await field", this.t);
    }
}
await new D8().go();
function* gen9(o) {
    o.t[1] = yield 1;
    console.log("yield", o.t);
}
const go9 = {
    t: [
        1,
        "a",
        true,
        0
    ]
};
const it = gen9(go9);
it.next();
go9.t = [
    2,
    "z",
    true,
    0
];
it.next("q");
function gt10(a, b, c) {
    let t = [
        1,
        a,
        true,
        ""
    ];
    const r = ()=>{
        t = [
            2,
            b,
            true,
            ""
        ];
        return c;
    };
    t[1] = r();
    return t;
}
console.log("generic", gt10("a", "z", "q"), gt10(1, 2, 3));
let deep11 = {
    a: {
        t: [
            1,
            "a",
            true,
            true
        ]
    }
};
const hd11 = ()=>{
    deep11.a.t = [
        2,
        "z",
        true,
        true
    ];
    return "q";
};
deep11.a.t[1] = hd11();
console.log("deep", JSON.stringify(deep11));
let nt12 = [
    [
        1,
        "a",
        0,
        0,
        0
    ],
    1
];
const hnt12 = ()=>{
    nt12 = [
        [
            2,
            "z",
            0,
            0,
            0
        ],
        2
    ];
    return "q";
};
nt12[0][1] = hnt12();
console.log("nested", nt12);
const hnt212 = ()=>{
    nt12[0] = [
        3,
        "y",
        0,
        0,
        0
    ];
    return "q";
};
nt12[0][1] = hnt212();
console.log("nested2", nt12);
let i13 = 0;
let ks = [
    1,
    2,
    0,
    0,
    ""
];
const hk13 = ()=>{
    ks = [
        7,
        8,
        0,
        0,
        ""
    ];
    return 0;
};
ks[0] = ks[1] = hk13();
console.log("chain", ks);
let l14 = [
    1,
    "a",
    0,
    0,
    true
];
[l14[0], l14[1]] = [
    (l14 = [
        8,
        "eight",
        0,
        0,
        true
    ], 4),
    "p"
];
console.log("pattern", l14);
class S15 {
    static t = [
        1,
        "a",
        0,
        "",
        0
    ];
    static h() {
        S15.t = [
            2,
            "z",
            0,
            "",
            0
        ];
        return "q";
    }
}
S15.t[1] = S15.h();
console.log("static", S15.t);
class Im16 {
    o;
    constructor(o){
        this.o = o;
    }
    next() {
        this.o.t = [
            2,
            "z",
            0,
            "",
            ""
        ];
        return "q";
    }
}
const io16 = {
    t: [
        1,
        "a",
        0,
        "",
        ""
    ]
};
const im = new Im16(io16);
io16.t[1] = im.next();
console.log("interface", io16.t);
class G217 {
    t = [
        1,
        "a",
        0,
        "",
        true
    ];
    get nx() {
        this.t = [
            2,
            "z",
            0,
            "",
            true
        ];
        return "q";
    }
    go() {
        this.t[1] = this.nx;
        console.log("getter", this.t);
    }
}
new G217().go();
let ar18 = [
    [
        1,
        "a",
        0,
        true,
        0
    ]
];
const har18 = ()=>{
    ar18 = [
        [
            2,
            "z",
            0,
            true,
            0
        ]
    ];
    return "q";
};
ar18[0][1] = har18();
console.log("array", ar18);
function par19(t, f) {
    t[1] = f();
    return t;
}
let pt19 = [
    1,
    "a",
    0,
    true,
    ""
];
console.log("param", par19(pt19, ()=>{
    pt19 = [
        2,
        "z",
        0,
        true,
        ""
    ];
    return "q";
}), pt19);
let big20 = [
    [
        "a"
    ],
    {
        k: 1
    }
];
const hb20 = ()=>{
    big20 = [
        [
            "b"
        ],
        {
            k: 2
        }
    ];
    return [
        "c"
    ];
};
big20[0] = hb20();
console.log("owned", JSON.stringify(big20));
function loop21() {
    let t = [
        0,
        "",
        "",
        0,
        0
    ];
    const r = (i)=>{
        if (i % 2 === 0) {
            t = [
                i,
                "n",
                "",
                0,
                0
            ];
        }
        return "v" + i;
    };
    for(let i = 0; i < 5; i++){
        t[1] = r(i);
    }
    return t;
}
console.log("loop", loop21());
let no22 = [
    1,
    "a",
    "",
    0,
    ""
];
const hno22 = ()=>"q";
no22[1] = hno22();
console.log("kept", no22);
let th23 = [
    1,
    "a",
    "",
    0,
    true
];
const hth23 = ()=>{
    th23 = [
        2,
        "z",
        "",
        0,
        true
    ];
    throw new Error("x");
};
try {
    th23[1] = hth23();
} catch (e) {
    console.log("throw", th23);
}
const cond24 = (c)=>{
    let t = [
        1,
        "a",
        "",
        "",
        0
    ];
    const r = ()=>{
        t = [
            2,
            "z",
            "",
            "",
            0
        ];
        return "q";
    };
    t[1] = c ? r() : "no";
    return JSON.stringify(t);
};
console.log("cond", cond24(true), cond24(false));
