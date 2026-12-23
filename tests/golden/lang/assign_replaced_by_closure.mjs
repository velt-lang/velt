// Node twin of assign_replaced_by_closure.velt.
class C {
    v = 1;
    w = {
        n: 1
    };
}
function cls() {
    let t = new C();
    const old = t;
    const r = ()=>{
        t = new C();
        return 9;
    };
    t.v = r();
    t.v += r();
    return `${old.v} ${t.v}`;
}
function lone() {
    let t = new C();
    const r = ()=>{
        t = new C();
        return 9;
    };
    t.v = r();
    t.v += r();
    return `${t.v}`;
}
function obj() {
    let t = {
        v: 1
    };
    const old = t;
    const r = ()=>{
        t = {
            v: 1
        };
        return 9;
    };
    t.v = r();
    return `${old.v} ${t.v}`;
}
function arr() {
    let t = [
        1,
        2
    ];
    const old = t;
    const r = ()=>{
        t = [
            1,
            2
        ];
        return 9;
    };
    t[0] = r();
    t[1] += r();
    return `${old.join()} ${t.join()}`;
}
function larr() {
    let t = [
        1,
        2
    ];
    const r = ()=>{
        t = [
            1,
            2
        ];
        return 9;
    };
    t[0] = r();
    t[1] += r();
    return t.join();
}
function read() {
    let t = [
        1,
        2
    ];
    const r = ()=>{
        t = [
            3,
            4
        ];
        return 1;
    };
    const a = t[r()];
    return `${a} ${t[r()]} ${t.join()}`;
}
function rec() {
    let t = {
        a: 1
    };
    const r = ()=>{
        t = {
            a: 1
        };
        return 9;
    };
    t.a = r();
    t["a"] += r();
    return JSON.stringify(t);
}
function twice() {
    let t = new C();
    const s = ()=>{
        t = new C();
    };
    const r = ()=>{
        s();
        return 9;
    };
    t.v = r();
    return `${t.v}`;
}
function inner() {
    let t = new C();
    const r = ()=>{
        const q = ()=>{
            t = new C();
        };
        q();
        return 9;
    };
    t.v = r();
    return `${t.v}`;
}
function passed() {
    let t = new C();
    const run = (f)=>f();
    t.v = run(()=>{
        t = new C();
        return 9;
    });
    return `${t.v}`;
}
function each() {
    let t = [
        0
    ];
    t[0] = [
        1,
        2
    ].map((x)=>{
        t = [
            x
        ];
        return x * 10;
    })[1];
    return t.join();
}
function deep() {
    let t = new C();
    const r = ()=>{
        t = new C();
        return 9;
    };
    t.w.n = r();
    return `${t.w.n}`;
}
function strs() {
    let t = {
        s: "a"
    };
    const o = t;
    const r = ()=>{
        t = {
            s: "b"
        };
        return "c";
    };
    t.s += r();
    return `${o.s} ${t.s}`;
}
function loop() {
    let t = new C();
    let n = 0;
    const next = (i)=>{
        if (i % 3 === 0) {
            t = new C();
        }
        return i;
    };
    for(let i = 0; i < 10; i++){
        t.v = next(i);
        n += t.v;
    }
    return n;
}
function same() {
    let t = new C();
    const r = ()=>{
        t.v = 5;
        return 9;
    };
    t.v = r();
    return `${t.v}`;
}
async function aw() {
    let t = new C();
    const r = async ()=>{
        t = new C();
        return 9;
    };
    t.v = await r();
    return `${t.v}`;
}
function val() {
    let t = new C();
    const old = t;
    const r = ()=>{
        t = new C();
        return 9;
    };
    const x = t.v = r();
    return `${x} ${old.v} ${t.v}`;
}
function tup() {
    let t = [
        1,
        "a"
    ];
    const r = ()=>{
        t = [
            2,
            "z"
        ];
        return "q";
    };
    t[1] = r();
    t[1] += r();
    return t[0] + t[1];
}
function gen(a, b) {
    let t = {
        v: a
    };
    const r = ()=>{
        t = {
            v: a
        };
        return b;
    };
    t.v = r();
    return t.v;
}
for (const [n, f] of [
    [
        "cls",
        cls
    ],
    [
        "lone",
        lone
    ],
    [
        "obj",
        obj
    ],
    [
        "arr",
        arr
    ],
    [
        "larr",
        larr
    ],
    [
        "read",
        read
    ],
    [
        "rec",
        rec
    ],
    [
        "twice",
        twice
    ],
    [
        "inner",
        inner
    ],
    [
        "passed",
        passed
    ],
    [
        "each",
        each
    ],
    [
        "deep",
        deep
    ],
    [
        "strs",
        strs
    ],
    [
        "same",
        same
    ],
    [
        "val",
        val
    ],
    [
        "tup",
        tup
    ]
]){
    console.log(n, f());
}
console.log("loop", loop(), "gen", gen(1, 2), gen("a", "b"), "aw", await aw());
