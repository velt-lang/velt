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
main();
