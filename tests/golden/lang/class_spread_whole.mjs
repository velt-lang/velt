// Node twin of class_spread_whole.velt.
class Base {
    q;
    y = 2;
    s = 1;
    #hidden = 9;
    constructor(q = "q"){
        this.q = q;
    }
    copy() {
        return {
            ...this
        };
    }
    rest() {
        const { y, ...r } = this;
        return r;
    }
    peek() {
        return this.#hidden + this.s;
    }
}
class Mid extends Base {
    last = true;
    t = [
        1
    ];
    o;
}
class Leaf extends Mid {
    z = [
        1
    ];
}
class Other extends Base {
    last = "s";
    n = null;
}
const spread = (p)=>({
        ...p
    });
for (const p of [
    new Base(),
    new Mid("a"),
    new Leaf(),
    new Other()
]){
    const c = spread(p);
    console.log(c);
    console.log(JSON.stringify(c), Object.keys(c).length);
    console.log({
        k: 1,
        ...p,
        y: 3
    }, {
        ...p,
        q: "z"
    });
    console.log(Object.assign({}, p), Object.assign({
        m: 1
    }, p));
    const { y, ...r } = p;
    console.log(y, r);
    console.log(p.copy(), p.rest());
}
function parameter({ y, ...o }) {
    return y + JSON.stringify(o);
}
console.log(parameter(new Mid()), parameter(new Other()), parameter(new Base()));
const log = [];
function make(name, mid) {
    log.push(name);
    return mid ? new Mid(name) : new Base(name);
}
console.log({
    ...make("a", true)
}, {
    b: make("b", false).y,
    ...make("c", true),
    y: log.length
});
console.log(log.join());
const held = [
    new Mid(),
    new Base()
];
console.log(held.map((x)=>({
        ...x
    })), {
    ...held[0],
    ...held[1]
}, [
    {
        in: {
            ...held[0]
        }
    }
]);
const copy = {
    ...held[0]
};
copy.y = 7;
console.log(held[0].y, copy.y);
const loose = {
    ...held[0]
};
console.log(loose.last, Object.keys(loose).length);
class Shape {
    name = "s";
    plain() {
        return {
            ...this,
            area: this.area()
        };
    }
}
class Circle extends Shape {
    r = 2;
    area() {
        return 3;
    }
}
class Square extends Shape {
    side = 4;
    get double() {
        return this.side * 2;
    }
    area() {
        return this.side;
    }
}
for (const s of [
    new Circle(),
    new Square()
]){
    console.log(s.plain(), {
        ...s,
        id: 1
    });
}
const base = new Mid();
const again = ()=>base;
console.log(Object.assign({}, {
    a: 1
}, again()), Object.assign({}, held[0]));
console.log(Object.assign({}, base), Object.assign({}, held.length > 0 ? base : again()));
console.log(Object.assign({}, new Base()));
