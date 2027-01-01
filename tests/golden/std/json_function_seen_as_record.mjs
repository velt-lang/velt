function tag() {}
const f = tag;
f.k = 1;
const r = f;
const ra = f;
const h = {
    a: 1,
    r,
    o: ra,
    n: r,
    s: r
};
const plain = {
    a: 2,
    r: {
        x: 1
    },
    o: {
        y: 2
    },
    n: null,
    s: {
        z: 3
    }
};
const texts = {
    a: 3,
    r: {},
    n: {
        q: 1
    },
    s: "s"
};
console.log(JSON.stringify({
    r
}), JSON.stringify([
    r
]), JSON.stringify([
    ra,
    {
        ra
    }
]));
console.log(JSON.stringify(h), JSON.stringify(plain), JSON.stringify(texts));
console.log(JSON.stringify(h, null, 2));
const m = {
    a: r,
    b: {
        z: 1
    }
};
const orNull = {
    a: r,
    b: null,
    c: {
        d: 1
    }
};
console.log(JSON.stringify(m), JSON.stringify(orNull));
console.log(JSON.stringify({
    r,
    ra,
    x: 1
}, (_k, v)=>v));
console.log(JSON.stringify({
    r,
    ra,
    x: 1
}, [
    "r",
    "x",
    "k"
]));
class Box {
    a;
    b;
    constructor(a, b){
        this.a = a;
        this.b = b;
    }
}
console.log(JSON.stringify([
    new Box(r, ra),
    new Box({
        q: 1
    }),
    new Box({
        q: 1
    }, {
        w: 1
    })
]));
const list = [
    r,
    {
        a: 1
    }
];
console.log(JSON.stringify(list), JSON.stringify({
    list,
    r
}, null, 1));
