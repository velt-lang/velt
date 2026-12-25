const seen = new Proxy({
    q: 1
}, {});
console.log(seen.q);
class U {
    k = {
        a: ""
    };
    n = {
        n: 0
    };
    t = {
        v: ""
    };
    o = {
        a: ""
    };
    d = {
        p: {
            x: ""
        }
    };
    l = [];
    r = {
        xs: [
            "i"
        ]
    };
    m = null;
}
const u = new U();
const a = u;
function key(o) {
    return "a" in o ? "a " + o.a : "b " + o.b;
}
a.k = {
    b: "x",
    z: 1
};
console.log(key(u.k));
a.k = {
    a: "y",
    z: 1
};
console.log(key(u.k));
a.n = {
    n: 2.5,
    z: 1
};
console.log(u.n.n);
a.n = {
    n: 7,
    z: 1
};
console.log(u.n.n);
for (const v of [
    "s",
    1.5,
    true
]){
    a.t = {
        v,
        z: 1
    };
    console.log(typeof u.t.v, u.t.v);
}
a.o = {
    b: 3,
    z: 1
};
console.log(u.o.b);
a.o = {
    a: "q",
    b: "r",
    z: 1
};
console.log(u.o.b);
a.d = {
    p: {
        y: 4,
        z: 1
    },
    z: 1
};
const p = u.d.p;
console.log("y" in p ? p.y : "no y");
a.l = [
    {
        b: "1",
        z: 1
    },
    {
        a: "2",
        z: 1
    }
];
console.log(u.l.map(key).join());
a.r = {
    xs: [
        1,
        2
    ],
    z: 1
};
console.log(u.r.xs.length, u.r.xs[1]);
a.r = {
    xs: [
        "s"
    ],
    z: 1
};
console.log(u.r.xs.length, u.r.xs[0]);
a.r = {
    xs: [],
    z: 1
};
console.log(u.r.xs.length);
a.m = {
    n: 300,
    z: 1
};
console.log(u.m === null || typeof u.m === "string" ? "no" : u.m.n);
a.m = "text";
console.log(u.m === null || typeof u.m === "string" ? u.m : "no");
const f = (o)=>key(o);
console.log(f({
    b: "arg",
    z: 1
}), f({
    a: "arg",
    z: 1
}));
