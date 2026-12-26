// The Node twin of tests/golden/std/inspect_cycles_any.velt; its .out is what Node 22 prints.
const x = {
    arr: null,
    y: {
        x: null,
        y: null
    }
};
x.y.x = x;
x.y.y = x.y;
console.log(x);
console.log([
    x
]);
const arr = [
    1
];
const o = {
    arr
};
arr.push(o);
console.log(o);
console.log(arr);
arr.push(arr);
console.log(arr);
const deep = [];
deep.push([
    [
        [
            deep,
            []
        ]
    ]
]);
console.log(deep);
const near = [];
near.push([
    [
        near,
        []
    ]
]);
console.log(near);
const two = {
    l: deep,
    r: deep
};
console.log(two);
const u = deep;
console.log(u, [
    u
]);
const shared = {
    n: 1
};
console.log([
    shared,
    shared
], {
    a: shared,
    b: [
        shared
    ]
});
const nested = [
    [
        1
    ],
    [
        [
            2
        ]
    ],
    [
        [
            [
                [
                    3
                ]
            ]
        ]
    ],
    [
        [
            [
                []
            ]
        ]
    ]
];
console.log(nested);
const long = [];
for(let i = 0; i < 9; i++){
    long.push({
        i,
        long
    });
}
console.log(long);
const e = [];
const p = {
    p: {
        q: {
            e,
            long
        }
    }
};
long.push(p);
console.log(p);
const t = {
    items: [],
    n: 1
};
t.items.push(t);
console.log(t);
console.log(t.items[0] === t, [
    t
]);
const key = {
    a: 1
};
const wm = new WeakMap();
wm.set(key, 1);
const ws = new WeakSet();
console.log(wm, ws, [
    wm,
    ws
]);
console.log({
    a: {
        b: {
            c: wm,
            d: ws
        }
    }
});
class Cache extends WeakMap {
    tag = "t";
    n = [
        1
    ];
}
class Seen extends WeakSet {
}
console.log(new Cache(), new Seen());
console.log({
    a: {
        b: {
            c: new Cache(),
            d: new Seen()
        }
    }
});
const w = wm;
console.log(w, [
    w
]);
