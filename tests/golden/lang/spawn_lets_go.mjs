// The same in Node, where a task is the call itself: what isn't reported prints this.
const spawn = (p) => (typeof p === "function" ? p() : p);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const catchPanic = (f) => f();

function counter() {
    let count = 0;
    return {
        inc: ()=>++count,
        get: ()=>count
    };
}
class Holds {
    c;
    constructor(c){
        this.c = c;
    }
}
class Watched {
    c;
    constructor(c){
        this.c = c;
    }
}
class Closes {
    c;
    constructor(c){
        this.c = c;
    }
    [Symbol.dispose]() {
        console.log("closed", this.c.get());
    }
}
async function tried(name, run) {
    try {
        console.log(name, await catchPanic(run));
    } catch (p) {
        const said = p.message;
        console.log(name, "|", said.includes("went to another task") ? "reported" : said);
    }
}
function* upTo(c, n) {
    for(let i = 0; i < n; i++){
        yield c.inc();
    }
}
async function goes() {
    await tried("used before", async ()=>{
        const c = counter();
        const run = async (n)=>c.inc() + n;
        const g = c.get();
        return await spawn(run(1)) + g;
    });
    await tried("used on another branch", async ()=>{
        const out = [];
        for (const x of [
            true,
            false
        ]){
            const c = counter();
            const run = async (n)=>c.inc() + n;
            if (x) {
                out.push(await spawn(run(1)));
            } else {
                out.push(c.get());
            }
        }
        return out.join();
    });
    await tried("returned from a branch", async ()=>{
        const f = async (x)=>{
            const c = counter();
            c.inc();
            const run = async (n)=>c.inc() + n;
            if (x) {
                return await spawn(run(1));
            }
            return c.get();
        };
        return `${await f(true)} ${await f(false)}`;
    });
    await tried("given again before", async ()=>{
        let c = counter();
        c.inc();
        const run = async (n)=>c.inc() + n;
        return (c.get() > 0 ? 10 : 0) + await spawn(run(1));
    });
    await tried("a closure of a closure", async ()=>{
        const c = counter();
        c.inc();
        const twice = ()=>c.inc() + c.inc();
        const run = async (n)=>twice() + n;
        return await spawn(run(1));
    });
    await tried("a name beside it", async ()=>{
        const { inc, get } = counter();
        get();
        const run = async (n)=>inc() + n;
        return await spawn(run(1));
    });
    await tried("a name for a part", async ()=>{
        const h = new Holds(counter());
        const part = h.c;
        part.inc();
        const run = async (n)=>part.inc() + n;
        return await spawn(run(1));
    });
    await tried("what holds it", async ()=>{
        const h = new Holds(counter());
        const c = new Holds(h.c).c;
        const run = async (n)=>c.inc() + n;
        return h.c.get() + await spawn(run(1));
    });
    await tried("an object it changes", async ()=>{
        const o = {
            n: 1,
            more: [
                1
            ]
        };
        const run = calling(()=>++o.n * 10 + o.more.push(2));
        const g = o.n;
        return await spawn(run(1)) * 10 + g;
    });
    await tried("a list it changes", async ()=>{
        const all = [
            "a"
        ];
        const run = calling(()=>all.push("c"));
        all.push("b");
        return await spawn(run(1));
    });
    await tried("a literal", async ()=>{
        const c = counter();
        const g = c.inc();
        return await spawn(async ()=>c.inc()) + g;
    });
    await tried("the rest of a pattern", async ()=>{
        const { inc, ...rest } = counter();
        const run = async (n)=>inc() * 10 + rest.get() + n;
        return await spawn(run(1));
    });
    await tried("a default in a pattern", async ()=>{
        const { inc, by = 5 } = {
            inc: counter().inc
        };
        const run = async (n)=>inc() + by + n;
        return await spawn(run(1));
    });
    await tried("made in a loop", async ()=>{
        let all = 0;
        for(let i = 0; i < 3; i++){
            const c = counter();
            const run = async (n)=>c.inc() + n;
            all += c.get();
            all += await spawn(run(i));
        }
        return all;
    });
    await tried("in a try", async ()=>{
        const c = counter();
        c.inc();
        const run = async (n)=>c.inc() + n;
        try {
            return await spawn(run(1));
        } catch (e) {
            return -1;
        } finally{
            await null;
        }
    });
    await tried("in a generator", async ()=>{
        const all = [];
        function* starts() {
            for(let i = 0; i < 2; i++){
                const c = counter();
                c.inc();
                const run = async (n)=>c.inc() + n;
                all.push(spawn(run(i)));
                yield i;
            }
        }
        const seen = [
            ...starts()
        ];
        return `${seen.join()} ${(await Promise.all(all)).join()}`;
    });
    await tried("a parameter", async ()=>{
        return await counted(counter());
    });
    await tried("a function value", async ()=>{
        const c = counter();
        const fs = [
            async (n)=>c.inc() + n
        ];
        return await spawn(fs[0](1));
    });
    await tried("goes on after", async ()=>{
        const c = counter();
        c.inc();
        const run = async (n)=>c.inc() + n;
        const t = spawn(run(1));
        await sleep(1);
        const d = counter();
        for (const _ of upTo(d, 3)){
            await null;
        }
        return await t * 10 + d.get();
    });
    await tried("given another value after", async ()=>{
        let c = counter();
        const run = made(c);
        const t = spawn(run(1));
        c = counter();
        c.inc();
        return await t * 10 + c.get();
    });
    await tried("through another function", async ()=>{
        const c = counter();
        const unused = ()=>c.inc();
        const start = (n)=>(async ()=>counter().inc() + n)();
        return await spawn(start(2));
    });
}
function made(c) {
    return async (n)=>c.inc() + n;
}
function calling(f) {
    return async (n)=>f() + n;
}
async function counted(c) {
    c.inc();
    const run = async (n)=>c.inc() + n;
    return await spawn(run(1));
}
async function sum(c, t) {
    return await t + c.get();
}
async function earlier() {
    const z = counter();
    const y = {
        z
    };
    console.log("any", y.z.get());
    await tried("a condition", async ()=>{
        const c = counter();
        const run = async (n)=>c.inc() + n;
        return c.get() === 0 ? await spawn(run(1)) : c.get();
    });
    await tried("an operand", async ()=>{
        const c = counter();
        c.inc();
        const run = async (n)=>c.inc() + n;
        return c.get() * 10 + await spawn(run(1));
    });
    await tried("both sides", async ()=>{
        const c = counter();
        const run = async (n)=>c.inc() + n;
        return c.get() === 0 && await spawn(run(1)) === 2;
    });
    await tried("an argument", async ()=>{
        const c = counter();
        c.inc();
        const run = async (n)=>c.inc() * 10 + n;
        return await spawn(run(c.get()));
    });
    await tried("an element", async ()=>{
        const c = counter();
        const run = async (n)=>c.inc() + n;
        return [
            c.get(),
            await spawn(run(1))
        ].join();
    });
    await tried("a text", async ()=>{
        const c = counter();
        const run = async (n)=>c.inc() + n;
        return `${c.get()} ${await spawn(run(1))}`;
    });
}
function rec(n) {
    return {
        n,
        ns: [
            n,
            n + 1
        ],
        c: counter()
    };
}
function churn() {
    const keep = [];
    for(let i = 0; i < 200; i++){
        keep.push(counter());
        keep[i].inc();
    }
    return keep.length - 200;
}
async function read() {
    const job = ()=>made(counter());
    await tried("the function called", async ()=>{
        const c = counter();
        c.inc();
        const f = (n, m)=>c.get() * 100 + n + m;
        return f(await spawn(job()(1)), churn());
    });
    await tried("an async one", async ()=>{
        const c = counter();
        c.inc();
        const f = async (n, m)=>c.get() * 100 + n + m;
        return await f(await spawn(job()(1)), await spawn(job()(2)) + churn());
    });
    await tried("one given to a task", async ()=>{
        const c = counter();
        const f = async (n)=>c.inc() * 10 + n;
        c.inc();
        return await spawn(f(await spawn(job()(1))));
    });
    await tried("a plain part", async ()=>{
        const o = rec(1);
        const same = o;
        same.n = 2;
        const h = rec(5);
        return `${o.n} ${await spawn(job()(h.n))} ${same.n}`;
    });
    await tried("a plain element", async ()=>{
        const o = rec(1);
        const same = o;
        same.n = 2;
        const h = rec(5);
        return `${o.n} ${await spawn(job()(h.ns[1]))} ${same.n}`;
    });
    await tried("a plain part beside", async ()=>{
        const o = rec(1);
        const same = o;
        same.n = 2;
        const h = rec(5);
        const add = (a, b, d)=>a * 100 + b * 10 + d;
        return add(h.n, await spawn(job()(1)), churn()) + same.n;
    });
}
async function stays() {
    await tried("used after", async ()=>{
        const c = counter();
        const run = async (n)=>c.inc() + n;
        return await spawn(run(1)) + c.get();
    });
    await tried("in the next round", async ()=>{
        const c = counter();
        let all = 0;
        for(let i = 0; i < 2; i++){
            all += c.get();
            const run = async (n)=>c.inc() + n;
            all += await spawn(run(i));
        }
        return all;
    });
    await tried("in a finally", async ()=>{
        const c = counter();
        const run = async (n)=>c.inc() + n;
        let r = 0;
        try {
            r = await spawn(run(1));
        } finally{
            r += c.get();
        }
        return r;
    });
    await tried("in a catch", async ()=>{
        const c = counter();
        const run = async (n)=>{
            if (c.inc() === 1) {
                throw new Error("no");
            }
            return n;
        };
        try {
            return await spawn(run(1));
        } catch (e) {
            return c.get();
        }
    });
    await tried("two names for a part", async ()=>{
        const h = new Holds(counter());
        const part = h.c;
        const same = part;
        const run = async (n)=>same.inc() + n;
        return await spawn(run(1)) + part.get();
    });
    await tried("a part of it by another name", async ()=>{
        const h = new Holds(counter());
        const part = h.c;
        const run = async (n)=>h.c.inc() + n;
        return await spawn(run(1)) + part.get();
    });
    await tried("gone through by a loop", async ()=>{
        const list = [
            counter(),
            counter()
        ];
        let all = 0;
        for (const c of list){
            const run = async (n)=>c.inc() + n;
            all += await spawn(run(1));
        }
        return all;
    });
    await tried("an operand before it", async ()=>{
        const c = counter();
        const run = async (n)=>c.inc() + n;
        return await sum(c, spawn(run(1)));
    });
    await tried("a weak reference to it", async ()=>{
        const h = new Watched(counter());
        const w = new WeakRef(h);
        h.c.inc();
        const n = await spawn(made(counter())(1));
        return `${n} ${w.deref() !== undefined}`;
    });
    await tried("its end is seen", async ()=>{
        const d = new Closes(counter());
        const c = d.c;
        const run = async (n)=>c.inc() + n;
        return await spawn(run(1));
    });
}
async function main() {
    console.log("goes");
    await goes();
    console.log("earlier");
    await earlier();
    console.log("read");
    await read();
    console.log("stays");
    await stays();
}

main();
