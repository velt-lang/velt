// Node twin of any_write_recursive_type.velt.
class Box {
    v = "a";
    list = "a";
    both = null;
    a = "a";
    b = 0;
    tree = 0;
    pair = "p";
    maybe;
}
function show(what, x) {
    console.log(what, JSON.stringify(x));
}
const box = new Box();
const r = box;
r.v = "b";
show("string", box.v);
r.v = {
    x: {
        y: "deep"
    },
    z: "w"
};
show("record", box.v);
r.list = [
    "c",
    [
        "d",
        [
            "e",
            []
        ]
    ]
];
show("list", box.list);
r.both = [
    1,
    "two",
    [
        true,
        null,
        {
            k: [
                3,
                {
                    m: "n"
                }
            ]
        }
    ]
];
show("both", box.both);
const as = [
    {
        name: "a1",
        bs: [
            {
                n: 1,
                by: "none"
            }
        ]
    },
    {
        name: "a2"
    }
];
r.a = as;
show("a", box.a);
const bs = {
    k: [
        {
            n: 2,
            by: [
                {
                    name: "a3"
                }
            ]
        },
        {
            n: 3,
            by: {
                l: [
                    {
                        name: "a4"
                    }
                ]
            }
        }
    ]
};
r.b = bs;
show("b", box.b);
r.b = {
    k: [
        {
            n: 4,
            by: "x"
        },
        {
            n: 5,
            by: "y"
        }
    ]
};
show("b", box.b);
r.b = [
    {
        n: 6,
        by: [
            {
                name: "a6"
            }
        ]
    }
];
show("b", box.b);
r.tree = [
    1,
    [
        2,
        [
            3
        ]
    ]
];
show("tree", box.tree);
r.pair = [
    "a",
    [
        "b",
        [
            "c"
        ]
    ]
];
show("pair", box.pair);
r.maybe = [
    [
        "m"
    ]
];
show("maybe", box.maybe);
r.maybe = undefined;
show("maybe", box);
const o = {
    v: "a",
    w: "a",
    x: 1,
    n: 1
};
const view = o;
view["v"] = [
    "c"
];
view["w"] = {
    k: {
        l: "m"
    }
};
view["x"] = {
    k: [
        1,
        {
            l: [
                false
            ]
        }
    ]
};
view["n"] = 2;
show("view", o);
view["v"] = [
    [
        "d",
        [
            "e"
        ]
    ],
    "f"
];
view["x"] = [
    [
        [
            [
                [
                    "deep"
                ]
            ]
        ]
    ]
];
show("view", o);
const p = {
    v: "a"
};
const pv = p;
pv["v"] = [
    "c",
    [
        "d",
        [
            5
        ]
    ]
];
show("other", pv["v"]);
class Node2 {
    name;
    kids = [];
    by = {};
    constructor(name){
        this.name = name;
    }
}
const root = new Node2("root");
const kid = new Node2("kid");
const rr = root;
rr.kids = [
    kid,
    new Node2("other")
];
rr.by = {
    kid
};
show("class", root);
console.log(root.kids[0] === kid, root.by["kid"] === kid);
const loop = [
    "l"
];
loop.push(loop);
r.list = loop;
const got = r.list;
console.log(got.length, got[0], got[1][1][0]);
const ring = {
    name: "ring"
};
ring.self = ring;
r.v = ring;
console.log(r.v.self.self.name);
function put(target, v) {
    target["v"] = v;
    return target.v;
}
show("generic", put({
    v: "a"
}, [
    "g",
    [
        "h"
    ]
]));
show("generic", put({
    v: 1
}, {
    g: [
        null,
        "h"
    ]
}));
