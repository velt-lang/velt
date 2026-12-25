// Node twin of tests/golden/lang/moved_elements_by_calls.velt.
const xs = [
    "a",
    null
];
if (xs[0] !== null) {
    xs.shift();
    const v = xs[0];
    const o = {
        v
    };
    console.log(o);
    const p = {
        v,
        n: 1,
        in: {
            w: v
        }
    };
    const l = [
        v,
        "z"
    ];
    console.log(p, JSON.stringify(p), l);
    switch(v){
        case "a":
            break;
        default:
            console.log("d");
    }
}
function drop(q) {
    q.shift();
}
class Queue {
    items = [
        "a",
        null
    ];
    name = "q";
    advance() {
        this.items.shift();
    }
    next() {
        if (this.items[0] !== null) {
            this.advance();
            const v = this.items[0];
            console.log(v);
            const o = {
                v,
                name: this.name
            };
            console.log(o, JSON.stringify(o));
        }
    }
    same() {
        if (this.items[0] !== null) {
            console.log(this.name);
            const v = this.items[0];
            return v.length;
        }
        return 0;
    }
}
const q = new Queue();
console.log(q.same());
q.next();
const ys = [
    "a",
    null
];
if (ys[0] !== null) {
    drop(ys);
    const v = ys[0];
    console.log(v);
    const l = [
        v,
        "z"
    ];
    console.log(l, JSON.stringify([
        v
    ]));
}
const f1 = (xs)=>{
    if (xs[0] !== null) {
        drop(xs);
        const v = xs[0];
        switch(v){
            case "a":
                return "a";
            case "b":
                return "b" + v.length;
            default:
                return "other";
        }
    }
    return "-";
};
console.log(f1([
    "a",
    null
]), f1([
    "a",
    "b"
]), f1([
    "a",
    "cc"
]));
const f2 = (xs)=>{
    if (xs[0] !== null) {
        xs.shift();
        switch(xs[0]){
            case "a":
                console.log("A");
                break;
            case "b":
                console.log("B");
        }
        console.log("after");
    }
};
f2([
    "a",
    null
]);
f2([
    "a",
    "b"
]);
const f3 = (ls)=>{
    if (ls[0] !== null) {
        ls.shift();
        const v = ls[0];
        switch(v){
            case "x":
                return "X";
            case "y":
                return "Y";
            default:
                {
                    return "none";
                }
        }
    }
    return "-";
};
console.log(f3([
    "x",
    null
]), f3([
    "x",
    "y"
]));
const f6 = (ms)=>{
    if (typeof ms[0] === "string") {
        ms.shift();
        const m = ms[0];
        switch(m){
            case "s":
                return "s" + m.length;
            default:
                return "n";
        }
    }
    return "-";
};
console.log(f6([
    "a",
    2
]), f6([
    "a",
    "s"
]));
const f7 = (xs)=>{
    if (xs[0] !== null) {
        xs.shift();
        const v = xs[0];
        switch(v){
            case 1:
                console.log("one");
            case 2:
                console.log("two");
            default:
                console.log("rest");
        }
    }
};
f7([
    1,
    null
]);
f7([
    1,
    1
]);
f7([
    1,
    2
]);
const box = {
    rows: [
        [
            "a",
            null
        ]
    ]
};
const g1 = (b)=>{
    b.rows[0].shift();
};
function g2(b) {
    g1(b);
}
const run = ()=>{
    if (box.rows[0][0] !== null) {
        g2(box);
        const v = box.rows[0][0];
        console.log(v);
        console.log(`${v}`);
    }
};
run();
function id(x) {
    return x;
}
function g3(xs) {
    if (xs[0] !== null) {
        const first = xs[0];
        const item = {
            first
        };
        const n = item.first.length + id(first).length;
        drop(xs);
        const out = [];
        out.push(item);
        const l = [
            first
        ];
        return n + l[0].length + out.length;
    }
    return 0;
}
console.log(g3([
    "abc"
]));
const k1 = (js)=>{
    if (js[0].kind === "a") {
        js.shift();
        const j = js[0];
        switch(j.kind){
            case "a":
                return "A" + j.n;
            default:
                return "other";
        }
    }
    return "-";
};
console.log(k1([
    {
        kind: "a",
        n: 1
    },
    {
        kind: "b",
        s: "s"
    }
]), k1([
    {
        kind: "a",
        n: 1
    },
    {
        kind: "a",
        n: 4
    }
]));
const k2 = (ls)=>{
    if (ls[0] !== null) {
        ls.shift();
        const l = ls[0];
        switch(l){
            case "x":
                return 1;
            case "y":
                return 2;
            default:
                return 3;
        }
    }
    return -2;
};
console.log(k2([
    "x",
    null
]), k2([
    "x",
    "y"
]));
const k3 = (xs)=>{
    if (xs[0] !== null) {
        xs.shift();
        const v = xs[0];
        switch(typeof v){
            case "string":
                return "s" + v.length;
            default:
                return "null";
        }
    }
    return "-";
};
console.log(k3([
    "a",
    null
]), k3([
    "a",
    "bc"
]));
const k4 = (xs)=>{
    if (xs[0] !== null) {
        xs.shift();
        const v = xs[0];
        switch(typeof v){
            case "string":
                return "s";
            case "object":
                return "o";
            default:
                return "d";
        }
    }
    return "-";
};
console.log(k4([
    "a",
    null
]), k4([
    "a",
    "bc"
]));
const k5 = (xs)=>{
    let t = 0;
    while(xs.length > 0){
        if (xs[0] !== null) {
            const v = xs[0];
            xs.shift();
            switch(v){
                case 1:
                    t += v;
                    break;
                case 2:
                    {
                        t += v * 10;
                        break;
                    }
                default:
                    t += v * 100;
            }
        } else {
            xs.shift();
        }
    }
    return t;
};
console.log(k5([
    1,
    2,
    null,
    3
]));
const k6 = (xs)=>{
    if (xs[0] !== null) {
        xs.shift();
        const v = xs[0];
        switch(v){
            case "a":
                console.log("a");
                break;
        }
        console.log("on", v);
    }
};
k6([
    "a",
    null
]);
k6([
    "a",
    "a"
]);
let m = "q";
function clear() {
    m = null;
}
if (m !== null) {
    clear();
    switch(m){
        case "q":
            console.log("q");
            break;
        default:
            console.log("default");
    }
}
class Holder {
    held;
    constructor(held){
        this.held = held;
        held.shift();
    }
}
const h1 = (zs)=>{
    if (zs[0] !== null) {
        new Holder(zs);
        const v = zs[0];
        console.log(v);
    }
};
h1([
    "a",
    null
]);
function take(o) {
    o.zs.shift();
}
const h2 = (zs)=>{
    if (zs[0] !== null) {
        take({
            zs
        });
        const v = zs[0];
        console.log(v);
    }
};
h2([
    "a",
    null
]);
function look(zs) {
    return zs.length;
}
const h3 = (zs)=>{
    if (zs[0] !== null) {
        const first = zs[0];
        const n = look(zs);
        const made = [
            1
        ].map(()=>first);
        const held = {
            first
        };
        const { length } = first;
        const get = ()=>first;
        return n + made[0].length + held.first.length + length + get().length;
    }
    return 0;
};
console.log(h3([
    "abc",
    null
]));
const m1 = (xs)=>{
    if (xs[0] !== null) {
        for(let i = 0; i < 2; i++){
            const v = xs[0];
            console.log(v);
            drop(xs);
        }
    }
};
m1([
    "a",
    null,
    "c"
]);
const m2 = (xs)=>{
    if (xs[0] !== null) {
        later();
        const v = xs[0];
        console.log(v);
    }
    function later() {
        drop(xs);
    }
};
m2([
    "a",
    null
]);
const m3 = (xs)=>{
    let n = 2;
    if (xs[0] !== null) {
        do {
            const v = xs[0];
            console.log(v);
            drop(xs);
        }while (--n > 0)
    }
};
m3([
    "a",
    null,
    "c"
]);
const m4 = (xs)=>{
    for (const k of [
        1,
        2
    ]){
        if (k === 2 || xs[0] !== null) {
            if (xs[0] !== null) {
                const v = xs[0];
                console.log(v, k);
            }
            drop(xs);
        }
    }
};
m4([
    "a",
    "b"
]);
