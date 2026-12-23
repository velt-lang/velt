const bad = async (x)=>{
    if (x > 1) {
        throw new RangeError("a" + x);
    }
    return x;
};
async function fn(x) {
    return await bad(x);
}
const wr = (h)=>h;
const call = (n, h)=>h(n);
const k = fn;
const typed = fn;
async function main() {
    const inner = (h, n)=>h(n);
    for (const n of [
        1,
        2
    ]){
        try {
            console.log("wr", await wr(fn)(n));
        } catch (e) {
            console.log("wr caught", e.message);
        }
        try {
            console.log("call", await call(n, k));
        } catch (e) {
            console.log("call caught", e.message);
        }
        try {
            console.log("typed", await wr(typed)(n));
        } catch (e) {
            console.log("typed caught", e.message);
        }
        try {
            console.log("union", await inner(fn, n));
        } catch (e) {
            console.log("union caught", e.message);
        }
    }
}
let held = (h)=>h;
const second = held;
const o = {
    wr: (h)=>h,
    a: {
        wr: (h)=>h
    }
};
const os = [
    (h)=>h
];
const make = ()=>(h)=>h;
const { taken } = {
    taken: (h)=>h
};
const m = new Map([
    [
        "a",
        (h)=>h
    ]
]);
class Holder {
    h;
    constructor(h){
        this.h = h;
    }
}
async function attempt(name, f) {
    try {
        console.log(name, await f());
    } catch (e) {
        console.log(name, "caught", e.message);
    }
}
async function holders() {
    for (const n of [
        1,
        2
    ]){
        await attempt("let", ()=>held(fn)(n));
        await attempt("second", ()=>second(k)(n));
        await attempt("field", ()=>o.wr(fn)(n));
        await attempt("deep", ()=>o.a.wr(k)(n));
        await attempt("element", ()=>os[0](fn)(n));
        await attempt("result", ()=>make()(k)(n));
        await attempt("pattern", ()=>taken(fn)(n));
        await attempt("map", ()=>m.get("a")(k)(n));
        await attempt("here", ()=>((h)=>h)(k)(n));
        await attempt("constructor", ()=>new Holder(fn).h(n));
        await attempt("then", ()=>Promise.resolve(n).then(k));
    }
}
async function all() {
    await main();
    await holders();
}
all();
