const o = {
    a: 1,
    b: 2
};
function id(x) {
    return x;
}
class Box {
    v;
    constructor(v){
        this.v = v;
    }
}
function made(s) {
    const v = o[s];
    const w = {
        v,
        twice: v * 2
    };
    const box = new Box(v);
    const xs = [
        v,
        1
    ].map((x)=>x + 1);
    return [
        id(v),
        w.v,
        w.twice,
        box.v + 1,
        ...xs
    ];
}
console.log(made("a"), made("b"));
const arrow = (s)=>o[s];
const block = (s)=>{
    const v = o[s];
    return v;
};
function plain(s) {
    return o[s];
}
const later = async (s)=>o[s];
class Reader {
    read(s) {
        return o[s];
    }
    first = o["a"];
}
console.log(arrow("a") + 1, block("b") + 1, plain("a") + 1, await later("b") + 1, new Reader().read("a") + new Reader().first);
const names = [
    "a",
    "b"
];
console.log(names.map((s)=>o[s]).map((x)=>x + 1), names.reduce((sum, s)=>sum + o[s], 0));
const pairs = names.map((s)=>[
        s,
        o[s]
    ]);
console.log(pairs, Object.fromEntries(pairs), names.sort((x, y)=>o[y] - o[x]));
const v = o["a"];
const list = [];
list.push(v, v);
list[1] = v + 5;
const seen = new Set([
    v
]);
console.log(list, seen, new Map([
    [
        "x",
        v
    ]
]).get("x") + 1, Math.max(v, 2), v.toString(), JSON.stringify({
    v
}), JSON.stringify(v));
let count = o["b"];
const bump = ()=>{
    count++;
};
bump();
count += 2;
console.log(count);
const items = {
    a: {
        n: 1,
        tags: [
            "p"
        ]
    },
    b: {
        n: 2,
        tags: [
            "q"
        ]
    }
};
function change(s, f) {
    const it = items[s];
    it.n = 5;
    it["n"]++;
    it.tags.push("z");
    it.tags[0] = "y";
    items[s].tags[1] += "!";
    const { n, ...others } = it;
    console.log(n, others, it[f], {
        ...it,
        n: 0
    }, [
        ...it.tags
    ], "n" in it, it === items.a);
    for (const t of it.tags){
        console.log(t);
    }
}
change("a", "n");
change("b", "tags");
console.log(items);
const ops = {
    inc: (x)=>x + 1,
    dbl: (x)=>x * 2
};
const op = ops["dbl"];
const same = op;
console.log(op(4), same(5), [
    1,
    2
].map(op));
function step(s) {
    let v = o[s];
    v++;
    ++v;
    const before = v--;
    const after = --v;
    return `${before} ${after} ${v}`;
}
console.log(step("a"), "|", step("zz"));
const named = {
    a: {
        n: 1,
        hi: ()=>"a"
    },
    b: {
        n: 2,
        hi: ()=>"b"
    }
};
function rename(s) {
    named[s].n = 5;
    named[s].n += 1;
    const it = named[s];
    it.n = it.n * 2;
    it.n++;
    return it.n;
}
console.log(rename("a"), named.a.n, named.b.n, named["b"].hi());
const shapes = {
    a: {
        kind: "circle",
        r: 1
    },
    b: {
        kind: "square",
        w: 2
    }
};
function area(s) {
    const shape = shapes[s];
    switch(shape.kind){
        case "circle":
            return shape.r * 3;
        case "square":
            return shape.w * shape.w;
    }
}
function side(s) {
    const shape = shapes[s];
    if (!shape) {
        return -1;
    }
    return shape.kind === "square" ? shape.w : shape.r;
}
console.log(area("a"), area("b"), side("a"), side("b"), side("zz"));
const first = o["a"];
const [x = first, y = o["b"]] = [];
const holder = {};
holder.f ??= first;
holder.f += first;
console.log(x, y, holder.f);
