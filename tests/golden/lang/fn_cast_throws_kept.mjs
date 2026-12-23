const src = {
    load (x) {
        if (x === "bad") {
            throw new RangeError("load " + x);
        }
        return 1;
    }
};
function start(f, key) {
    return f(key, {});
}
function useData(fetcher, key) {
    return start(fetcher, key);
}
function load(arg, ctx) {
    return Promise.resolve(src.load(arg));
}
function half(n) {
    if (n % 2 !== 0) {
        throw new RangeError("odd " + n);
    }
    return src.load(n) + n / 2;
}
function pick() {
    return half;
}
class Holder {
    step;
    constructor(s){
        this.step = s;
    }
}
function attempt(name, f) {
    try {
        console.log(name, f());
    } catch (e) {
        console.log(name, "caught", e.message);
    }
}
async function main() {
    for (const key of [
        "x",
        "bad"
    ]){
        try {
            console.log(await useData(load, key));
        } catch (e) {
            console.log("caught", e.message);
        }
    }
    const kept = half;
    const holder = new Holder(half);
    const steps = [
        half,
        (n)=>half(n + 1)
    ];
    for (const n of [
        4,
        5
    ]){
        attempt("called", ()=>half(n));
        attempt("variable", ()=>kept(n));
        attempt("returned", ()=>pick()(n));
        attempt("field", ()=>holder.step(n));
        attempt("first", ()=>steps[0](n));
        attempt("second", ()=>steps[1](n));
        try {
            console.log("here", kept(n), half(n));
        } catch (e) {
            console.log("here caught", e.message);
        }
    }
}
main();
