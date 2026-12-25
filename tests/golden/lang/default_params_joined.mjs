// Node twin of default_params_joined.velt: prints its .out.

const add = (a, b = 10)=>a + b;
class K {
    op = add;
    ops = [
        add
    ];
    static s = add;
    call() {
        return this.op(1) + this.ops[0](2);
    }
}
console.log(new K().call(), K.s(3));
class L {
    static s = (a, b = 10)=>a + b;
    ops = [
        (a, b = 10)=>a + b
    ];
}
console.log(L.s(1), new L().ops[0](1));
const one = (a, b)=>a + (b ?? 100);
const two = (a, b)=>a * b;
let u = one;
console.log(u(1, 2));
u = two;
console.log(u(3, 4));
const minus = (a, b)=>a - b;
const plus = add;
console.log(plus(1));
const both = {
    add,
    minus
};
for (const [k, f] of Object.entries(both)){
    console.log(k, f(9, 1));
}
const table = {
    a: {
        run: add
    },
    s: {
        run: minus
    }
};
console.log(Object.values(table).map((v)=>v.run(8, 2)), table.a.run(1));
const either = [
    add,
    minus
];
for (const f of either){
    console.log(f(8, 2));
}
const objects = [
    {
        run: add
    },
    {
        run: minus
    }
];
console.log(objects.map((o)=>o.run(8, 2)));
const nn = (a, b = 5)=>`${a}${b}`;
const n2 = nn;
console.log(n2(1), n2(1, null), n2(1, undefined));
function f([x, y] = [
    1,
    2
]) {
    return x + y;
}
console.log(f(), f([
    5,
    5
]));
class M {
    go([n, s] = [
        1,
        "a"
    ], [[p, q], r] = [
        [
            1,
            2
        ],
        "z"
    ]) {
        return `${n}${s}${p}${q}${r}`;
    }
}
console.log(new M().go(), new M().go([
    4,
    "b"
], [
    [
        7,
        8
    ],
    "y"
]));
const rep = ([a, b] = [
    "p",
    3
])=>a.repeat(b);
console.log(rep(), rep([
    "q",
    2
]));
const n = (s, t = null, u = 1)=>`${s}${t}${u}`;
const m = n;
console.log(m("a"), m("a", "b"), m("a", undefined, null), m("a", null, 4));
const held = {
    n,
    k: [
        n
    ]
};
console.log(held.n("o"), held.k[0]("k", "x"));
class Fields {
    one = (x = 3)=>x ?? -1;
    two = (s, t = "z")=>s + t;
}
const fields = new Fields();
console.log(fields.one(), fields.one(null), fields.one(5), fields.two("a"), fields.two("a", null));
const step = (x)=>x.go(x.by);
console.log(step({
    kind: "up",
    by: 1,
    go: (n)=>n + 1
}), step({
    kind: "down",
    by: 2,
    go: (n)=>-n
}));
