function a(u) {
    switch(typeof u){
        case "string":
            return u.toUpperCase();
        case "number":
            return u.toFixed(1);
        case "boolean":
            {
                const b = u;
                return b ? "yes" : "no";
            }
        case "function":
            return "f";
        case "object":
            {
                if (u === null) {
                    return "null";
                }
                if (Array.isArray(u)) {
                    return "arr" + u.length;
                }
                return "keys " + Object.keys(u).join();
            }
        case "bigint":
            return "big";
        default:
            return "d";
    }
}
for (const v of [
    "x",
    1.25,
    true,
    false,
    ()=>1,
    null,
    [
        1,
        2
    ],
    {
        q: 1,
        r: 2
    },
    BigInt(5),
    undefined,
    Symbol("s")
]){
    console.log(a(v));
}
function fall(u) {
    let s = "";
    switch(typeof u){
        case "string":
            s += u.length;
        case "number":
            s += "|" + String(u);
            break;
        default:
            s = "none";
    }
    return s;
}
console.log(fall("abc"), fall(3), fall({}));
function assigned(u) {
    switch(typeof u){
        case "string":
            u = 5;
            return typeof u;
        default:
            return "z";
    }
}
console.log(assigned("a"), assigned(1));
function later(u) {
    switch(typeof u){
        case "string":
            return ()=>String(u) + "!";
        case "number":
            {
                const n = u;
                return ()=>(n + 1).toString();
            }
    }
    return ()=>"o";
}
console.log(later("a")(), later(2)(), later(null)());
function lits(u) {
    switch(u){
        case "a":
        case "b":
            {
                const s = u;
                return s + u.length;
            }
        case 1:
            return "one" + (u + 1);
        case 2:
        case 3:
            return "n" + u.toFixed(1);
        case true:
            return "t";
        case null:
            return "nul";
        case undefined:
            return "und";
    }
    return "rest";
}
console.log([
    "a",
    "b",
    1,
    2,
    3,
    true,
    null,
    undefined,
    {},
    "c"
].map((x)=>lits(x)).join(" "));
async function as(u) {
    switch(typeof u){
        case "number":
            await null;
            return u + 1;
        case "string":
            await null;
            return u.length;
    }
    return 0;
}
as(4).then(async (x)=>console.log(x, await as("four"), await as(null)));
class C {
    v;
    d;
    constructor(v, d){
        this.v = v;
        this.d = d;
    }
    get() {
        switch(typeof this.v){
            case "string":
                return "s";
        }
        const v = this.v;
        switch(typeof v){
            case "number":
                return "n" + v.toFixed(2);
        }
        return this.d;
    }
}
console.log(new C("a", 1).get(), new C(2, 1).get(), new C({}, 1).get());
function err(e) {
    try {
        throw e;
    } catch (x) {
        switch(typeof x){
            case "string":
                return x.trim();
            case "object":
                return x instanceof Error ? x.message : "obj";
        }
        return "?";
    }
}
console.log(err(" s "), err(new Error("m")), err({}), err(1));
const j = {
    k: 1
};
console.log(a(j));
class Foo {
    n;
    constructor(n){
        this.n = n;
    }
    hi() {
        return "foo" + this.n;
    }
}
function gen(x) {
    return typeof x + String(x);
}
function o(u) {
    switch(typeof u){
        case "object":
            {
                if (u instanceof Foo) {
                    return u.hi();
                }
                if (u !== null && "k" in u) {
                    return "has k " + JSON.stringify(u);
                }
                const f = u;
                return f === null ? "null" : "z" + f.z;
            }
        case "string":
            {
                let v = u;
                v += "!";
                const w = u;
                return gen(u) + v + w.length;
            }
        case "number":
            {
                const xs = [
                    u,
                    1
                ];
                return gen(u) + xs.map((x)=>x + 1).join();
            }
        case "function":
            {
                const f = u;
                return "f" + f();
            }
    }
    return "-" + String(u);
}
console.log(o(new Foo(3)), o({
    k: 1
}), o({
    z: 4
}), o(null), o("s"), o(2), o(()=>7), o(true), o(undefined));
function re(u) {
    if (u === "a") {
        u = 7;
        if (typeof u === "number") {
            return "seven" + (u + 1);
        }
    }
    let w = u;
    while(w === "loop"){
        w = 1;
    }
    return String(w);
}
console.log(re("a"), re("loop"), re("b"));
function clos(u) {
    if (u === "c") {
        const v = u;
        return ()=>v + v.length;
    }
    return ()=>typeof u;
}
console.log(clos("c")(), clos(4)());
function nots(u) {
    if (u !== "a" && u !== 1) {
        return "neither";
    }
    return String(u);
}
console.log(nots("a"), nots(1), nots(null));
function loose(u) {
    if (u == "1") {
        return typeof u;
    }
    return "no";
}
console.log(loose(1), loose("1"), loose(2));
const recs = {
    x: 1,
    y: 2
};
function look(u) {
    switch(u){
        case "x":
        case "y":
            return recs[u];
    }
    return 0;
}
console.log(look("x"), look("y"), look("z"));
let count = 0;
function next() {
    count++;
    return count === 1 ? "p" : 5;
}
const got = next();
if (got === "p") {
    console.log(got.padStart(3, "."), count);
}
function nan(u, n) {
    return u === n ? "eq" + u.toFixed(0) : "ne";
}
console.log(nan(NaN, NaN), nan(-0, 0), nan(1e21, 1e21));
function gobj(u) {
    let t = 0;
    for (const x of u === "abc" ? u : ""){
        t += x.length;
    }
    return t;
}
console.log(gobj("abc"), gobj(1));
