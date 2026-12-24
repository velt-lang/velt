// Node twin of json_function_members.velt: prints its .out.

const s = {
    n: 1,
    set: (n)=>{}
};
console.log(JSON.stringify(s));
console.log(JSON.stringify({
    a: 1,
    p: Promise.resolve(1)
}));
console.log(JSON.stringify(Promise.resolve("x")), JSON.stringify([
    Promise.resolve(1)
]));
const m = {
    a: ()=>{},
    b: ()=>{},
    c: null,
    d: ()=>1,
    e: "e",
    f: null,
    g: ()=>2,
    h: null,
    i: ()=>{},
    z: 1
};
console.log(JSON.stringify(m));
console.log(JSON.stringify(m, null, 2));
const m2 = {
    b: null,
    c: ()=>{},
    d: "d",
    e: ()=>3,
    f: "f",
    h: undefined,
    i: undefined,
    z: 2
};
console.log(JSON.stringify(m2), JSON.stringify([
    m,
    m2
]));
console.log(JSON.stringify([
    ()=>1,
    ()=>2
]));
const t = [
    1,
    ()=>{},
    "x"
];
console.log(JSON.stringify(t));
const mix = [
    1,
    ()=>{},
    2
];
console.log(JSON.stringify(mix));
const mn = [
    null,
    ()=>{}
];
console.log(JSON.stringify(mn));
const r = {
    x: ()=>{}
};
console.log(JSON.stringify(r), JSON.stringify({
    r,
    y: 1
}));
const r2 = {
    x: ()=>{},
    y: 2,
    z: ()=>{}
};
console.log(JSON.stringify(r2));
const r3 = {
    x: ()=>{},
    y: null
};
console.log(JSON.stringify(r3));
class A {
    k = 1;
}
class B extends A {
    cb = ()=>{};
    extra = "any";
    last = 3;
    p = Promise.resolve(2);
}
const as = [
    new A(),
    new B()
];
console.log(JSON.stringify(as), JSON.stringify(new B()));
const sym = Symbol("s");
console.log(JSON.stringify({
    sym,
    one: 1
}), JSON.stringify([
    sym
]));
const CA = A;
console.log(JSON.stringify({
    C: CA,
    one: 1
}), JSON.stringify([
    CA
]));
function gen(x) {
    return JSON.stringify({
        x,
        f: (y)=>y
    });
}
console.log(gen(1), gen("s"), gen([
    1
]), gen(()=>1));
console.log(JSON.stringify(s, [
    "n",
    "set"
]));
console.log(JSON.stringify(s, (k, v)=>k === "n" ? 5 : v));
console.log(JSON.stringify(m, (k, v)=>v), JSON.stringify([
    m2,
    m
], (k, v)=>v));
console.log(JSON.stringify(r2, (k, v)=>v), JSON.stringify(r, (k, v)=>v), JSON.stringify(mix, (k, v)=>v));
console.log(JSON.stringify({
    p: Promise.resolve(1),
    a: [
        Promise.resolve(2)
    ]
}, (k, v)=>v));
const an = {
    s,
    m,
    mix,
    r2,
    t,
    p: Promise.resolve(1)
};
console.log(JSON.stringify(an));
let j = JSON.stringify({
    get g () {
        return ()=>1;
    },
    h: 1
});
console.log(j);
class Counter {
    n = 2;
    extra = "e";
    set(n) {}
}
const lit = {
    n: 1,
    set (n) {}
};
const counter = new Counter();
console.log(JSON.stringify(lit), JSON.stringify(counter), JSON.stringify([
    counter,
    lit
]));
console.log(JSON.stringify({
    counter,
    lit
}));
function impl(x) {
    return x;
}
const two = impl;
console.log(JSON.stringify({
    two,
    k: 1
}), JSON.stringify([
    two
]));
const held = {
    c: null,
    d: ()=>1,
    e: null
};
const dyn = held;
console.log(JSON.stringify(dyn), JSON.stringify([
    dyn
]), Object.keys(dyn).length);
