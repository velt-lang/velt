// check: no leaks
// A tuple of numbers under a second name is the tuple it was taken from, for as long as the name
// lives: the object it came from may go, or be given another tuple (#5643).

const junk = [];
const churn = ()=>{
    for(let i = 0; i < 6; i++){
        junk.push([
            i + 100,
            i
        ]);
    }
    junk.length = 1;
};
const keep = [];
function byPat({ a }, x) {
    x.a = [
        70,
        7
    ];
    churn();
    a[0]++;
    return a[0];
}
function byPar(a, x) {
    x.a = [
        70,
        7
    ];
    churn();
    a[0]++;
    return a[0];
}
function readPar(a, x) {
    x.a = [
        70,
        7
    ];
    churn();
    return a[0] + a[1];
}
function reassign(a) {
    a = [
        a[0] + 1,
        9
    ];
    a[1]++;
    return ()=>a[0] + a[1];
}
function reassign2(a) {
    a[0]++;
    a = [
        a[0] + 1,
        9
    ];
    churn();
    return a[0] + a[1];
}
async function apar(a, x) {
    await null;
    x.a = [
        70,
        7
    ];
    churn();
    await null;
    a[0]++;
    return a[0] + a[1];
}
async function apat({ a }, x) {
    x.a = [
        70,
        7
    ];
    churn();
    await null;
    a[0]++;
    return a[0] + a[1];
}
function forOf(xs) {
    const o = [];
    for (const t of xs){
        xs[0] = [
            90,
            9
        ];
        xs[1] = [
            91,
            9
        ];
        churn();
        t[0]++;
        o.push(t[0]);
        keep.push(()=>t[0]);
    }
    return o;
}
function forPat(xs) {
    const o = [];
    for (const { a } of xs){
        for (const q of xs){
            q.a = [
                90,
                9
            ];
        }
        churn();
        a[0]++;
        o.push(a[0]);
        keep.push(()=>a[0]);
    }
    return o;
}
function entries(m) {
    const o = [];
    for (const [k, v] of m){
        m.set(k, [
            80,
            8
        ]);
        churn();
        v[0]++;
        o.push(v[0]);
        keep.push(()=>v[1]);
    }
    return o;
}
function sw(u, h) {
    switch(u.k){
        case "p":
            {
                const { v } = u;
                h.u = {
                    k: "q",
                    w: [
                        1,
                        1
                    ]
                };
                churn();
                v[0]++;
                return v[0];
            }
        case "q":
            {
                const { w } = u;
                h.u = {
                    k: "p",
                    v: [
                        2,
                        2
                    ]
                };
                churn();
                w[1]++;
                return w[1];
            }
    }
}
async function main() {
    const mk = ()=>({
            a: [
                1,
                2
            ],
            n: 1
        });
    let x = mk();
    console.log(byPat(x, x), x.a);
    x = mk();
    console.log(byPar(x.a, x), x.a);
    x = mk();
    console.log(readPar(x.a, x), x.a);
    x = mk();
    const f = reassign(x.a);
    churn();
    console.log(f(), x.a);
    x = mk();
    console.log(reassign2(x.a), x.a);
    x = mk();
    console.log(await apar(x.a, x), x.a);
    x = mk();
    console.log(await apat(x, x), x.a);
    const xs = [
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
    ];
    console.log(forOf(xs), xs);
    const ys = [
        mk(),
        mk()
    ];
    console.log(forPat(ys), ys);
    console.log(entries(new Map([
        [
            "a",
            [
                1,
                2
            ]
        ],
        [
            "b",
            [
                3,
                4
            ]
        ]
    ])));
    const h = {
        u: {
            k: "p",
            v: [
                5,
                6
            ]
        }
    };
    console.log(sw(h.u, h), sw(h.u, h));
    const p2 = apar([
        4,
        4
    ], mk());
    const g = async ()=>{
        const { a } = x;
        x.a = [
            0,
            0
        ];
        await null;
        churn();
        a[1]++;
        return a[0] * 100 + a[1];
    };
    x = mk();
    console.log(await p2, await g(), x.a);
    churn();
    console.log(keep.map((k)=>k()).join());
    let t = [
        1,
        2
    ];
    const c = ()=>{
        t = [
            t[0] + 1,
            0
        ];
    };
    const old = t;
    c();
    c();
    churn();
    old[1] = 8;
    console.log(old, t);
    try {
        const { a } = mk();
        churn();
        a[0] = 6;
        throw new Error(a.join());
    } catch (e) {
        console.log(e.message);
    }
}
main();
function outlives() {
    const x = {
        a: [
            1,
            2
        ],
        n: 1
    };
    const { a } = x;
    a[0] = 5;
    return ()=>a[0];
}
function counted() {
    const x = {
        a: [
            1,
            2
        ],
        n: 1
    };
    const { a } = x;
    const f = ()=>{
        a[0]++;
    };
    f();
    f();
    x.a = [
        7,
        8
    ];
    churn();
    f();
    return `${a[0]} ${x.a[0]}`;
}
const later = outlives();
churn();
console.log(later(), counted());
