// Node twin of any_struct_union.velt.
class Square {
    side = 2;
    area() {
        return this.side * this.side;
    }
}
function fails(n) {
    if (n > 5) {
        throw new Error("too many");
    }
    return n > 2 ? "text" : {
        id: n
    };
}
function show(slots) {
    const e = slots.head();
    console.log(typeof e, typeof e === "string" ? e : e.id);
}
show({
    head: ()=>fails(1)
});
show({
    head: ()=>fails(3)
});
try {
    show({
        head: ()=>fails(9)
    });
} catch (e) {
    console.log(e.message);
}
const list = [
    ()=>fails(2),
    ()=>fails(4)
];
for (const f of list){
    const e = f();
    console.log(typeof e === "string" ? e : e.id);
}
function either(k) {
    if (k > 9) {
        throw new Error("k");
    }
    return k === 0 ? null : k === 1 ? {
        id: 1
    } : {
        id: 2,
        name: "m"
    };
}
const held = (k)=>either(k);
const back = held;
for (const k of [
    0,
    1,
    2
]){
    const v = back(k);
    console.log(v === null ? "null" : v.id);
}
const values = [
    {
        id: 7
    },
    "s",
    new Square(),
    4,
    [
        1,
        2
    ]
];
for (const v of values){
    const x = v;
    if (typeof x === "string") {
        console.log("string", x);
    } else if (typeof x === "number") {
        console.log("number", x);
    } else if (Array.isArray(x)) {
        console.log("array", x.length);
    } else if (x instanceof Square) {
        console.log("square", x.area());
    } else {
        console.log("node", x.id);
    }
}
const mark = {
    id: 3,
    name: "long enough to be allocated"
};
const again = mark;
console.log(typeof again === "string" ? again : again.name, mark.id);
for (const v of [
    mark,
    {
        id: 5
    },
    new Square(),
    null
]){
    const x = v;
    console.log(x === null ? "null" : typeof x);
}
const rec = {
    v: {
        id: 9
    },
    w: {
        id: 1,
        name: "q"
    }
};
const h = rec;
console.log(typeof h.v === "string" ? h.v : h.v.id, h.w?.name);
