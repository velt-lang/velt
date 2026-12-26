// The Node twin of tests/golden/lang/readonly_array_same_shape.velt.
const yes = Math.random() < 2;
function flat() {
    const u = yes ? {
        list: [
            1
        ],
        name: "a"
    } : null;
    const v = yes ? {
        list: [
            2
        ],
        name: "b"
    } : null;
    const w = yes ? {
        list: [
            3
        ],
        name: "c"
    } : null;
    const x = yes ? {
        list: [
            4
        ],
        name: "d"
    } : undefined;
    console.log(u, v, w, x, u === null);
    const c = {
        list: [
            5
        ],
        name: "e"
    };
    const y = yes ? c : null;
    const z = yes ? null : c;
    if (y !== null) {
        y.name = "f";
    }
    console.log(c.name, y === c, z);
    function f(p) {
        return p === null ? "-" : p.name + p.list.length;
    }
    console.log(f(yes ? {
        list: [
            1,
            2
        ],
        name: "g"
    } : null), f(v), f(null), f(c));
    const b = {
        list: [
            6
        ],
        name: "h"
    };
    const ab = b;
    b.list.push(7);
    ab.name = "i";
    console.log(ab.list, b.name, [
        ab,
        c,
        b
    ].length);
    const xs = yes ? [
        b,
        c
    ] : [];
    const m = new Map([
        [
            "k",
            yes ? b : null
        ]
    ]);
    console.log(xs.length, m.get("k")?.name);
}
flat();
function holdingItself() {
    const a = yes ? {
        kids: [
            {
                kids: [],
                n: 2
            }
        ],
        n: 1
    } : null;
    const b = yes ? {
        kids: [
            {
                kids: [],
                n: 4
            }
        ],
        n: 3
    } : null;
    function sum(t) {
        return t === null ? 0 : t.n + t.kids.map((k)=>sum(k)).reduce((p, q)=>p + q, 0);
    }
    console.log(sum(a), sum(b), a, b);
    const r4 = {
        n: 1,
        up: null,
        tags: [
            "x"
        ]
    };
    const c = yes ? {
        n: 2,
        up: r4,
        tags: []
    } : null;
    const d = yes ? {
        n: 3,
        up: r4,
        tags: [
            "y"
        ]
    } : null;
    r4.n = 9;
    console.log(c?.up?.n, d?.up?.n, c, d);
}
holdingItself();
function inside() {
    const g = yes ? {
        list: [
            1
        ],
        v: 2
    } : null;
    const h = yes ? {
        list: [
            "a"
        ],
        v: "b"
    } : null;
    const o1 = yes ? {
        in: {
            xs: [
                1
            ]
        },
        k: "o"
    } : null;
    const o2 = yes ? {
        in: {
            xs: [
                2
            ]
        },
        k: "p"
    } : null;
    const o3 = yes ? {
        in: {
            xs: [
                3
            ]
        },
        k: "q"
    } : null;
    const f1 = yes ? {
        list: [
            1
        ],
        f: (x)=>x.length
    } : null;
    const f2 = yes ? {
        list: [
            1
        ],
        f: (x)=>x.length + 1
    } : null;
    const t1 = yes ? {
        t: [
            1,
            [
                "s"
            ]
        ]
    } : null;
    const t2 = yes ? {
        t: [
            2,
            [
                "u"
            ]
        ],
        q: [
            1
        ]
    } : null;
    console.log(g, h, o1, o2, o3, f1?.f([
        1,
        2
    ]), f2?.f([
        1,
        2
    ]), t1, t2);
    const u1 = yes ? {
        in: {
            xs: [
                1
            ]
        },
        k: "u"
    } : {
        z: [
            1
        ]
    };
    const u2 = yes ? {
        z: [
            2
        ]
    } : {
        in: {
            xs: [
                1
            ]
        },
        k: "u"
    };
    const u3 = yes ? {
        z: [
            3
        ]
    } : {
        in: {
            xs: [
                1
            ]
        },
        k: "u"
    };
    const u4 = yes ? {
        z: [
            4
        ]
    } : null;
    console.log(u1, u2, u3, u4, "z" in u1, "z" in u2);
}
inside();
