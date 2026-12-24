// Node twin of json_generic_subclass.velt: prints its .out.

class B {
    k = 1;
}
class G extends B {
    v;
    constructor(v){
        super();
        this.v = v;
    }
}
const b = new G(2);
console.log(JSON.stringify(b));
const bs = [
    new B(),
    new G("s"),
    b
];
console.log(JSON.stringify(bs), JSON.stringify({
    b,
    r: {
        x: b
    }
}));
console.log(JSON.stringify(b, null, 1));
class Own extends B {
    v;
    constructor(v){
        super();
        this.v = v;
    }
    toJSON(key) {
        return `own ${key}`;
    }
}
const own = new Own(true);
console.log(JSON.stringify(own), JSON.stringify([
    own,
    b
]), JSON.stringify({
    own
}));
class H extends G {
    h = "h";
}
class Mid extends B {
    mid = true;
}
class Low extends Mid {
    pair;
    constructor(t, u){
        super();
        this.pair = [
            t,
            u
        ];
    }
}
const low = new Low(1, "u");
const all = [
    new H("s"),
    new Mid(),
    low,
    new G(low),
    new G([
        b,
        own
    ])
];
console.log(JSON.stringify(all), JSON.stringify(low));
class A {
    a;
    constructor(a){
        this.a = a;
    }
}
class Same extends A {
    same = 1;
}
class More extends A {
    more;
    constructor(a, more){
        super(a);
        this.more = more;
    }
}
const as = [
    new A(1),
    new Same(2),
    new More(3, "m")
];
console.log(JSON.stringify(as));
const u = new G(null);
const o = {
    b: new G([
        1,
        2
    ]),
    n: new G({
        x: 1
    })
};
console.log(JSON.stringify(u), JSON.stringify(o));
class Box {
    toJSON() {
        return new G("in");
    }
}
console.log(JSON.stringify(new Box()), JSON.stringify([
    new Box()
]));
class Node2 {
    next = null;
}
class Named extends Node2 {
    name;
    constructor(name){
        super();
        this.name = name;
    }
}
const first = new Named("first");
first.next = new Named(2);
console.log(JSON.stringify(first));
first.next.next = first;
try {
    console.log(JSON.stringify(first));
} catch (e) {
    console.log(e instanceof TypeError);
}
class Tagged extends Map {
    tag;
    constructor(tag){
        super();
        this.tag = tag;
    }
}
const m = new Tagged("t");
console.log(JSON.stringify(m), JSON.stringify([
    m,
    new Map([
        [
            "a",
            1
        ]
    ])
]));
const keys = [];
const text = JSON.stringify(bs, (k, x)=>{
    keys.push(k);
    return typeof x === "number" ? x + 1 : x;
});
console.log(text, keys.join());
console.log(JSON.stringify([
    b,
    own
], (k, x)=>k === "v" ? 9 : x), JSON.stringify(all, [
    "k",
    "v",
    "h"
]));
const any1 = {
    b,
    own
};
console.log(JSON.stringify(any1));
