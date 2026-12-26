// The Node twin of tests/golden/lang/any_array_callback_changes.velt; its .out is what Node 22 prints.
function run(name, make, f) {
    const a = make();
    const seen = [];
    const r = f(a, seen);
    console.log(name, "|", seen.join(","), "|", String(r), "|", a.length);
}
const numbers = ()=>[
        1,
        2,
        3
    ];
const strings = ()=>[
        "one of them",
        "another one",
        "the third of them"
    ];
const more = (a)=>{
    if (a.length < 8) {
        a.push(a[0]);
    }
};
const fewer = (a)=>{
    if (a.length > 2) {
        a.pop();
    }
};
for (const [kind, make] of [
    [
        "numbers",
        numbers
    ],
    [
        "strings",
        strings
    ]
]){
    console.log(kind);
    for (const [name, change] of [
        [
            "more",
            more
        ],
        [
            "fewer",
            fewer
        ]
    ]){
        const note = (a, s, x)=>{
            s.push(String(x));
            change(a);
        };
        run(`forEach ${name}`, make, (a, s)=>a.forEach((x)=>note(a, s, x)));
        run(`map ${name}`, make, (a, s)=>a.map((x)=>{
                note(a, s, x);
                return x;
            }));
        run(`filter ${name}`, make, (a, s)=>a.filter((x)=>{
                note(a, s, x);
                return true;
            }));
        run(`some ${name}`, make, (a, s)=>a.some((x)=>{
                note(a, s, x);
                return false;
            }));
        run(`every ${name}`, make, (a, s)=>a.every((x)=>{
                note(a, s, x);
                return true;
            }));
        run(`find ${name}`, make, (a, s)=>a.find((x)=>{
                note(a, s, x);
                return false;
            }));
        run(`findIndex ${name}`, make, (a, s)=>a.findIndex((x)=>{
                note(a, s, x);
                return x === undefined;
            }));
        run(`reduce ${name}`, make, (a, s)=>a.reduce((p, x)=>{
                note(a, s, x);
                return p + x;
            }));
        run(`reduceRight ${name}`, make, (a, s)=>a.reduceRight((p, x)=>{
                note(a, s, x);
                return p + x;
            }));
        run(`flatMap ${name}`, make, (a, s)=>a.flatMap((x)=>{
                note(a, s, x);
                return [
                    x,
                    x
                ];
            }));
    }
}
run("replaced numbers", numbers, (a, s)=>a.filter((x, i)=>{
        s.push(String(x));
        a[i] = x * 10;
        return x !== 2;
    }));
run("replaced strings", strings, (a, s)=>a.filter((x, i)=>{
        s.push(String(x));
        a[i] = "something else";
        return x.length > 11;
    }));
class Item {
    name;
    constructor(name){
        this.name = name;
    }
    toString() {
        return this.name;
    }
}
run("replaced objects", ()=>[
        new Item("first"),
        new Item("second"),
        new Item("third")
    ], (a, s)=>a.filter((x, i)=>{
        s.push(x.name);
        a[i] = new Item("new");
        return i > 0;
    }));
