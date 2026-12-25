// Node twin of json_function_members_replaced.velt: prints its .out.

const v = {
    n: 1,
    f: ()=>1,
    q: ()=>{},
    z: null,
    u: ()=>{},
    s: Symbol("s"),
    e: 2
};
const named = (k, x)=>k == "f" || k == "u" || k == "s" ? k : x;
console.log(JSON.stringify(v, named), JSON.stringify([
    v
], named));
console.log(JSON.stringify(v, (k, x)=>{
    console.log(k);
    return x;
}));
console.log(JSON.stringify(v, (k, x)=>k == "f" ? null : x));
const r = {
    f: ()=>1,
    g: ()=>2
};
console.log(JSON.stringify(r, named), JSON.stringify(r, (k, x)=>x));
const r2 = {
    f: ()=>1,
    g: 2,
    h: ()=>3
};
console.log(JSON.stringify(r2, named));
const mark = (k, x)=>typeof x === "function" ? `fn ${k}` : typeof x === "symbol" ? "sy" : x;
console.log(JSON.stringify(v, mark), JSON.stringify(r, mark), JSON.stringify(r2, mark));
class A {
    x = 1;
    cb = ()=>5;
    opt;
    a = ()=>7;
    m() {}
}
class B extends A {
    last = ()=>"l";
}
const list = [
    new A(),
    new B()
];
console.log(JSON.stringify(list, mark), JSON.stringify(new B(), (k, x)=>typeof x === "function" ? x() : x, 1));
const d = {
    v,
    r,
    list,
    h: {
        only: ()=>1
    },
    g: [
        ()=>1
    ]
};
console.log(JSON.stringify(d, mark));
const empty = {};
console.log(JSON.stringify(empty, mark), JSON.stringify({
    f: ()=>1
}, mark), JSON.stringify({
    f: ()=>1
}, (k, x)=>x));
const keyed = {
    b: 1,
    "2": ()=>2,
    a: ()=>3,
    "1": 4
};
console.log(JSON.stringify(keyed, mark), JSON.stringify(keyed, named));
const p1 = {
    a: ()=>{},
    b: ()=>{},
    d: ()=>{}
};
const p2 = {
    b: null,
    d: undefined
};
console.log(JSON.stringify([
    p1,
    p2
], mark));
const keys = (k, x)=>k == "a" || k == "b" || k == "d" ? k : x;
console.log(JSON.stringify(p1, keys), JSON.stringify([
    p1,
    p2
], (k, x)=>x));
const some = [
    {
        a: "a",
        b: "b",
        c: 4,
        e: "e",
        f: "f"
    },
    {
        a: ()=>{},
        b: ()=>{},
        c: ()=>{},
        e: ()=>{},
        f: ()=>{}
    },
    {
        b: null,
        c: null,
        e: undefined,
        f: null
    },
    {
        c: "c",
        e: undefined,
        f: undefined
    }
];
console.log(JSON.stringify(some));
console.log(JSON.stringify(some, mark), JSON.stringify(some, (k, x)=>x));
class Late {
    a;
    u = undefined;
}
const late = new Late();
console.log(JSON.stringify(late));
late.a = ()=>{};
late.u = 3;
console.log(JSON.stringify(late));
late.a = "a";
late.u = ()=>{};
console.log(JSON.stringify(late), JSON.stringify([
    late
], mark));
const ts = [
    {
        b: "1",
        f: ()=>1,
        a: 1
    },
    {
        a: 1,
        f: ()=>1,
        b: "1"
    },
    {
        g: ()=>{},
        f: ()=>1,
        n: 2,
        b: "2"
    },
    {
        f: ()=>1,
        b: "3"
    }
];
console.log(JSON.stringify(ts, mark));
const own = ts;
console.log(JSON.stringify(own, mark), JSON.stringify(ts));
const seen = [];
JSON.stringify(ts, (k, x)=>{
    seen.push(`${k}:${typeof x}`);
    return x;
});
console.log(seen.join(" "));
class Kept {
    z = 1;
    f = ()=>1;
    get g() {
        return 1;
    }
    static s = ()=>2;
    #h = ()=>1;
}
console.log(JSON.stringify(new Kept(), mark));
JSON.stringify({
    d: undefined
}, (k, x)=>{
    console.log(k, typeof x);
    return x;
});
