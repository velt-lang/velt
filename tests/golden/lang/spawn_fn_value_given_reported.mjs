// The same in Node, where a task is the call itself: what isn't reported prints this.
const spawn = (p) => (typeof p === "function" ? p() : p);
const catchPanic = (f) => f();

class Counter {
    n = 0;
}
class Holder {
    f;
    constructor(f){
        this.f = f;
    }
}
async function run(f) {
    f();
    return f();
}
async function use(h) {
    return h.f();
}
async function all(fs) {
    let s = 0;
    for (const f of fs){
        s += f();
    }
    return s;
}
async function both(f, g) {
    return f() * 100 + g();
}
async function record(o) {
    return o.f() * 100 + o.g();
}
async function three(f, g, h) {
    return [
        f(),
        g(),
        h()
    ].join();
}
async function tried(name, way) {
    try {
        console.log(name, "|", await catchPanic(way));
    } catch (p) {
        const said = p.message;
        console.log(name, "|", said.replace(/ \(at .*/, said.includes("still held") ? " reported" : said));
    }
}
function counting() {
    let n = 0;
    return ()=>++n;
}
async function main() {
    await tried("a variable", async ()=>{
        let n = 0;
        const f = ()=>++n;
        const t = spawn(run(f));
        f();
        return await t + n;
    });
    await tried("only the variable", async ()=>{
        let n = 0;
        const t = spawn(run(()=>++n));
        n++;
        return await t + n;
    });
    await tried("an object", async ()=>{
        const c = new Counter();
        const t = spawn(run(()=>++c.n));
        return await t + c.n;
    });
    await tried("to several", async ()=>{
        const f = counting();
        return (await Promise.all([
            spawn(run(f)),
            spawn(run(f))
        ])).join();
    });
    await tried("in a class", async ()=>{
        const h = new Holder(counting());
        return await spawn(use(h)) + h.f();
    });
    await tried("an element", async ()=>{
        const fs = [
            counting(),
            counting()
        ];
        return await spawn(run(fs[0])) + fs[0]();
    });
    await tried("a list", async ()=>{
        const fs = [
            counting(),
            counting()
        ];
        return await spawn(all(fs)) + fs[1]();
    });
    await tried("through a function value", async ()=>{
        const f = counting();
        const g = async (h)=>h();
        return await spawn(g(f)) + f();
    });
    await tried("two, the variable read after", async ()=>{
        let n = 0;
        const t = await spawn(both(()=>++n, ()=>n += 10));
        return t + n;
    });
    await tried("two, one stays", async ()=>{
        let n = 0;
        const g = ()=>n += 10;
        const t = await spawn(both(()=>++n, ()=>n));
        return t + g();
    });
    await tried("two, to two tasks", async ()=>{
        let n = 0;
        const f = ()=>++n;
        const g = ()=>n += 10;
        return (await Promise.all([
            spawn(run(f)),
            spawn(run(g))
        ])).join();
    });
    await tried("done with two", async ()=>{
        let n = 0;
        return await spawn(both(()=>++n, ()=>n += 10));
    });
    await tried("done with two, one reads", async ()=>{
        let n = 0;
        return await spawn(both(()=>++n, ()=>n));
    });
    await tried("done with two by name", async ()=>{
        let n = 0;
        const f = ()=>++n;
        const g = ()=>n += 10;
        f();
        return await spawn(both(f, g));
    });
    await tried("done with two in a list", async ()=>{
        let n = 0;
        return await spawn(all([
            ()=>++n,
            ()=>n += 2
        ]));
    });
    await tried("done with two in a record", async ()=>{
        let n = 0;
        return await spawn(record({
            f: ()=>++n,
            g: ()=>n += 2
        }));
    });
    await tried("done with three", async ()=>{
        let n = 0;
        return await spawn(three(()=>++n, ()=>n += 10, ()=>n));
    });
    await tried("done with it", async ()=>await spawn(run(counting())));
    await tried("done with it by name", async ()=>{
        const f = counting();
        f();
        return await spawn(run(f));
    });
    await tried("done with a list", async ()=>{
        const fs = [
            counting(),
            counting()
        ];
        fs[0]();
        return await spawn(all(fs));
    });
    await tried("the variable read before", async ()=>{
        const c = new Counter();
        const f = ()=>++c.n;
        f();
        const n = c.n;
        return n * 10 + await spawn(run(f));
    });
    await tried("changes nothing", async ()=>{
        const c = new Counter();
        c.n = 4;
        const f = ()=>c.n;
        return await spawn(run(f)) + f() + c.n;
    });
}
main();
