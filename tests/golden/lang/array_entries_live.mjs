// Node twin of array_entries_live.velt.
const long = "a text that is long enough for the heap ";
function grow() {
    const xs = [
        long + 1,
        long + 2
    ];
    for (const [i, x] of xs.entries()){
        if (xs.length < 4) {
            xs.push(x + i);
        }
        console.log(i, x);
    }
}
function shrink(xs) {
    for (const [i, x] of xs.entries()){
        if (i === 0) {
            xs.pop();
        }
        if (i === 1) {
            xs[2] = 9;
        }
        console.log(i, x, xs.length);
    }
}
function refill(xs) {
    let t = "";
    for (const [i, x] of xs.entries()){
        if (i === 0) {
            xs.length = 0;
            for(let k = 0; k < 4; k++){
                xs.push({
                    s: long + "new" + k,
                    n: k
                });
            }
        }
        t += i + x.s.slice(-4) + x.n + " ";
    }
    return t;
}
function replaced() {
    let xs = [
        long + 1,
        long + 2
    ];
    for (const [i, x] of xs.entries()){
        xs = [
            long + "other"
        ];
        console.log(i, x);
    }
    const o = {
        v: [
            long + 3,
            long + 4
        ]
    };
    const same = o;
    for (const [i, x] of o.v.entries()){
        same.v = [];
        console.log(i, x, o.v.length);
    }
    const rows = [
        [
            long + 5,
            long + 6
        ]
    ];
    for (const [i, x] of rows[0].entries()){
        rows[0] = [];
        console.log(i, x, rows[0].length);
    }
    let maybe = [
        long + 7,
        long + 8
    ];
    for (const [i, x] of maybe.entries()){
        if (maybe !== null && maybe.length < 3) {
            maybe.push("added");
        }
        if (i === 1) {
            maybe = null;
        }
        console.log(i, x, maybe === null);
    }
}
class Queue {
    items = [
        long + 1
    ];
    run() {
        for (const [i, x] of this.items.entries()){
            if (i < 2) {
                this.add(x.slice(-2) + i);
            }
            if (i === 2) {
                this.items = [];
            }
            console.log(i, x, this.items.length);
        }
    }
    add(x) {
        this.items.push(x);
    }
}
function patterns(ps) {
    for (const [i, { s, n = 7 }] of ps.entries()){
        if (ps.length < 3) {
            ps.push({
                s: "z",
                n: 5
            });
        }
        console.log(i, s, n);
    }
    for (const e of ps.entries()){
        if (ps.length < 4) {
            ps.push({
                s: "y",
                n: 6
            });
        }
        console.log(e[0], e[1].s, e.length);
    }
    for (const [, p] of ps.entries()){
        p.n += 10;
    }
    for (const [i] of ps.entries()){
        console.log(i, ps[i].n);
    }
    for (let [i, p] of ps.entries()){
        i += 1;
        p = {
            s: "own",
            n: i
        };
        console.log(i, p.s, p.n);
    }
    outer: for (const [i, a] of ps.entries()){
        for (const [j, b] of ps.entries()){
            if (j > i) {
                continue outer;
            }
            if (i === 2) {
                break outer;
            }
            console.log(i, j, a.n + b.n);
        }
    }
    const later = [];
    for (const [i, p] of ps.entries()){
        later.push(()=>i + p.s);
    }
    console.log(later.map((f)=>f()).join());
}
function* each(xs) {
    for (const [i, x] of xs.entries()){
        yield x + i;
    }
}
async function waits(xs) {
    for (const [i, x] of xs.entries()){
        await Promise.resolve();
        if (i === 0) {
            xs.push(long + "after");
        }
        console.log(i, x);
    }
}
function throws(xs) {
    for (const [i, x] of xs.entries()){
        xs.push(long + "more");
        if (i === 1) {
            throw new Error(x);
        }
    }
}
grow();
shrink([
    1,
    2,
    3,
    4
]);
console.log(refill([
    {
        s: long + "a",
        n: 1
    },
    {
        s: long + "b",
        n: 2
    }
]));
replaced();
new Queue().run();
patterns([
    {
        s: long + "c",
        n: 1
    },
    {
        s: long + "d",
        n: 2
    }
]);
const walked = [
    long + 1
];
for (const x of each(walked)){
    if (walked.length < 3) {
        walked.push(long + "g");
    }
    console.log(x);
}
try {
    throws([
        long + 7,
        long + 8
    ]);
} catch (e) {
    if (e instanceof Error) {
        console.log(e.message);
    }
}
waits([
    long + 9
]);
