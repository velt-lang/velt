// The same in Node, where a task is the call itself: what isn't reported prints this.
const spawn = (p) => (typeof p === "function" ? p() : p);
const catchPanic = (f) => f();

function counter() {
    let count = 0;
    return {
        inc: ()=>++count,
        get: ()=>count
    };
}
function job() {
    const c = counter();
    return async (n)=>c.inc() + n;
}
function calling(...fs) {
    return async (n)=>fs.reduce((all, f)=>all * 10 + f(), 0) + n;
}
function churn() {
    const keep = [];
    for(let i = 0; i < 100; i++){
        let n = 40;
        const c = {
            inc: ()=>n += 2,
            get: ()=>n
        };
        c.inc();
        keep.push(c);
    }
    return keep.length - 100;
}
async function tried(name, run) {
    try {
        console.log(name, await catchPanic(run));
    } catch (p) {
        const said = p.message;
        console.log(name, "|", said.includes("went to another task") ? "reported" : said);
    }
}
async function goes() {
    await tried("a number two change", async ()=>{
        let n = 0;
        return await spawn(calling(()=>++n, ()=>n += 10)(1));
    });
    await tried("one reads", async ()=>{
        let n = 0;
        return await spawn(calling(()=>++n, ()=>n)(1));
    });
    await tried("three", async ()=>{
        let n = 0;
        const run = calling(()=>++n, ()=>++n, ()=>n);
        return await spawn(run(1));
    });
    await tried("used before", async ()=>{
        let n = 0;
        const f = ()=>++n;
        f();
        const run = calling(f, ()=>n);
        n += 2;
        const k = n;
        return await spawn(run(1)) * 10 + k;
    });
    await tried("a text", async ()=>{
        let s = "a";
        return await spawn(calling(()=>(s += "b").length, ()=>s.length)(1));
    });
    await tried("an object, replaced", async ()=>{
        let c = counter();
        const next = ()=>{
            c = counter();
            return c.inc();
        };
        return await spawn(calling(()=>c.inc(), next, ()=>c.inc())(1));
    });
    await tried("one of each round", async ()=>{
        let all = 0;
        for(let i = 0; i < 3; i++){
            let n = i;
            all = all * 100 + await spawn(calling(()=>++n, ()=>n)(0));
        }
        return all;
    });
    await tried("on one branch", async ()=>{
        const out = [];
        for (const x of [
            true,
            false,
            true
        ]){
            let n = 0;
            const run = calling(()=>++n, ()=>n);
            if (x) {
                out.push(await spawn(run(1)));
            } else {
                out.push(n);
            }
        }
        return out.join();
    });
}
async function used() {
    await tried("read", async ()=>{
        let c = counter();
        const fs = [
            ()=>(c = counter()).inc()
        ];
        c.inc();
        const t = await spawn(job()(1));
        churn();
        return t * 100 + c.get() * 10 + fs[0]();
    });
    await tried("assigned", async ()=>{
        let c = counter();
        const fs = [
            ()=>(c = counter()).inc(),
            ()=>c.inc()
        ];
        const t = await spawn(job()(1));
        churn();
        c = counter();
        return t * 100 + c.inc() * 10 + fs[1]();
    });
    await tried("a number, read", async ()=>{
        let n = 3;
        const fs = [
            ()=>++n
        ];
        const t = await spawn(job()(1));
        churn();
        return t * 100 + n * 10 + fs[0]();
    });
    await tried("a number, assigned", async ()=>{
        let n = 3;
        const fs = [
            ()=>++n
        ];
        const t = await spawn(job()(1));
        churn();
        n = 5;
        return t * 100 + fs[0]();
    });
    await tried("a number, changed", async ()=>{
        let n = 3;
        const fs = [
            ()=>++n
        ];
        const t = await spawn(job()(1));
        churn();
        n += 2;
        n++;
        return t * 100 + fs[0]() * 10 + n;
    });
    await tried("a list", async ()=>{
        let l = [
            1,
            2
        ];
        const fs = [
            ()=>(l = [
                    7,
                    8,
                    9
                ]).length
        ];
        const t = await spawn(job()(1));
        churn();
        l.push(3);
        return t * 100 + l.length * 10 + fs[0]();
    });
    await tried("captured again", async ()=>{
        let n = 3;
        const fs = [
            ()=>++n
        ];
        const t = await spawn(job()(1));
        churn();
        fs.push(()=>n * 10);
        return t * 100 + fs[0]() + fs[1]();
    });
    await tried("in the next round", async ()=>{
        let n = 0;
        const fs = [
            ()=>++n
        ];
        let all = 0;
        for(let i = 0; i < 3; i++){
            all = all * 10 + n;
            all += await spawn(job()(1));
            churn();
            fs[0]();
        }
        return all;
    });
    await tried("assigned in the next round", async ()=>{
        let n = 0;
        const fs = [
            ()=>++n
        ];
        for(let i = 0; i < 3; i++){
            n = i;
            await spawn(job()(1));
            churn();
        }
        return fs[0]();
    });
    await tried("a loop's own", async ()=>{
        const fs = [];
        let all = 0;
        for(let i = 0; i < 3; i++){
            fs.push(()=>++i);
            all += await spawn(job()(1));
            churn();
        }
        return all * 100 + fs[0]() * 10 + fs.length;
    });
    await tried("a loop's own, not named again", async ()=>{
        const fs = [];
        let all = 0;
        for(let i = 0, k = 5; all < 6; i++){
            fs.push(()=>++k);
            all += await spawn(job()(1));
            churn();
        }
        return all * 100 + fs.reduce((s, f)=>s + f(), 0);
    });
    await tried("in a finally", async ()=>{
        let n = 3;
        const fs = [
            ()=>++n
        ];
        let r = 0;
        try {
            r = await spawn(job()(1));
            churn();
        } finally{
            r = r * 10 + n;
        }
        return r * 10 + fs[0]();
    });
    await tried("in a catch", async ()=>{
        let n = 3;
        const fs = [
            ()=>++n
        ];
        const fails = async ()=>{
            throw new Error("no");
        };
        try {
            return await spawn(fails());
        } catch (e) {
            churn();
            n = n * 10;
            return fs[0]();
        }
    });
    await tried("on one branch only", async ()=>{
        let all = 0;
        for (const x of [
            true,
            false
        ]){
            let n = 3;
            const fs = [
                ()=>++n
            ];
            all = all * 100 + await spawn(job()(1));
            churn();
            if (x) {
                all += n * 10;
            }
            all += fs[0]();
        }
        return all;
    });
}
async function given(n, s, way) {
    const fs = [
        ()=>++n,
        ()=>(s += "b").length
    ];
    let r = 0;
    if (way % 2 === 1) {
        if (way === 3) {
            r += await spawn(job()(1));
            churn();
        } else {
            n = 4;
            s = "abc";
        }
        r += await spawn(job()(2));
        churn();
    }
    return r * 100 + fs[0]() * 10 + fs[1]();
}
async function each(...fs) {
    return fs.reduce((all, f)=>all * 10 + f(), 0);
}
async function kept() {
    await tried("a counter in it", async ()=>{
        let c = counter();
        c = counter();
        c.inc();
        return await spawn(calling(()=>c.inc(), ()=>(c = counter()).inc())(1));
    });
    await tried("a counter in it, shared", async ()=>{
        let c = counter();
        const fs = [
            ()=>(c = counter()).inc(),
            ()=>c.get()
        ];
        fs[0]();
        const t = await spawn(calling(()=>c.inc())(1));
        return t * 10 + fs[1]();
    });
    await tried("beside one in use", async ()=>{
        let n = 0;
        let c = counter();
        const t = await spawn(calling(()=>++n, ()=>(c = counter()).inc(), ()=>c.inc())(1));
        return t * 10 + n;
    });
    await tried("nothing of it is given", async ()=>{
        let n = 0;
        const f = ()=>++n;
        f();
        const g = each;
        return await spawn(g(()=>1, ()=>2));
    });
    await tried("many", async ()=>{
        let [a, b, c, d, e] = [
            1,
            2,
            3,
            4,
            5
        ];
        let [f, g, h, i, j] = [
            1,
            2,
            3,
            4,
            5
        ];
        const one = ()=>++a + ++b + ++c + ++d + ++e;
        const two = ()=>++f + ++g + ++h + ++i + ++j;
        const all = ()=>a + b + c + d + e + f + g + h + i + j;
        return await spawn(calling(one, two, all)(1));
    });
}
async function declaredAfter() {
    await tried("a number", async ()=>{
        const t = spawn(job()(1));
        let n = 0;
        const fs = [
            ()=>++n,
            ()=>n
        ];
        churn();
        return await t * 100 + fs[0]() * 10 + fs[1]();
    });
    await tried("an object", async ()=>{
        const t = await spawn(job()(1));
        let c = counter();
        const fs = [
            ()=>(c = counter()).inc(),
            ()=>c.inc()
        ];
        return t * 100 + fs[0]() * 10 + fs[1]();
    });
    await tried("by a pattern", async ()=>{
        const t = await spawn(job()(1));
        let [n, c] = [
            3,
            counter()
        ];
        const fs = [
            ()=>++n,
            ()=>(c = counter()).inc()
        ];
        return t * 100 + fs[0]() * 10 + fs[1]() + n + c.get();
    });
    await tried("in a loop", async ()=>{
        let all = 0;
        for(let i = 0; i < 3; i++){
            all += await spawn(job()(i));
            let n = i;
            const fs = [
                ()=>++n,
                ()=>n
            ];
            churn();
            all = all * 10 + fs[0]() + fs[1]();
        }
        return all;
    });
    await tried("in another case", async ()=>{
        let all = 0;
        for (const x of [
            "a",
            "b",
            "a",
            "b"
        ]){
            switch(x){
                case "a":
                    let n = 1;
                    const fs = [
                        ()=>++n,
                        ()=>n
                    ];
                    all = all * 10 + fs[0]() + fs[1]();
                    break;
                default:
                    all += await spawn(job()(1));
                    churn();
            }
        }
        return all;
    });
}
async function told() {
    await tried("read after", async ()=>{
        let n = 0;
        const t = await spawn(calling(()=>++n, ()=>n += 10)(1));
        return t + n;
    });
    await tried("assigned after", async ()=>{
        let n = 0;
        const run = calling(()=>++n, ()=>n);
        const t = await spawn(run(1));
        n = 5;
        return t + n;
    });
    await tried("one stays", async ()=>{
        let n = 0;
        const g = ()=>n += 10;
        const t = await spawn(calling(()=>++n)(1));
        return t + g();
    });
    await tried("to two tasks", async ()=>{
        let n = 0;
        const a = calling(()=>++n);
        const b = calling(()=>n += 10);
        return (await Promise.all([
            spawn(a(1)),
            spawn(b(1))
        ])).join();
    });
}
async function main() {
    console.log("goes");
    await goes();
    console.log("used");
    await used();
    console.log("given");
    for(let i = 0; i < 8; i++){
        await tried("way " + i % 4, ()=>given(i, "a", i % 4));
    }
    console.log("kept");
    await kept();
    console.log("declared after");
    await declaredAfter();
    console.log("told");
    await told();
}
main();
