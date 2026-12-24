async function bad(n, m) {
    for(let i = 0; i < n; i++){
        await null;
    }
    throw new Error(m);
}
let log = [];
async function work(n, m) {
    try {
        await bad(n, m);
    } finally{
        log.push(`cleaned ${m}`);
    }
    return 0;
}
async function goesOn(n) {
    for(let i = 0; i < n; i++){
        await null;
        log.push(`step ${i}`);
    }
    return n;
}
async function outer(p) {
    const v = await p;
    return v + 1;
}
async function through(p) {
    return p;
}
async function timed(ms) {
    try {
        await new Promise((done)=>{
            setTimeout(done, ms);
        });
        log.push("timer");
    } finally{
        log.push("after the timer");
    }
    return ms;
}
async function never() {
    await new Promise((_done)=>{});
    log.push("never");
    return 0;
}
class Job {
    running;
    constructor(n){
        this.running = work(n, `job ${n}`);
    }
}
async function show(name, f) {
    log = [];
    try {
        log.push(String(await f()));
    } catch (e) {
        log.push(`caught ${e.message}`);
    }
    for(let i = 0; i < 25; i++){
        await null;
    }
    console.log(`${name}: ${log.join(", ")}`);
}
async function main() {
    for (const n of [
        0,
        1,
        3
    ]){
        await show(`work ${n}`, async ()=>{
            const p = work(n, "a");
            return await Promise.all([
                p,
                bad(0, "b")
            ]);
        });
        await show(`work ${n} last`, async ()=>{
            const p = work(n, "a");
            return await Promise.all([
                bad(1, "b"),
                p
            ]);
        });
        await show(`through ${n}`, async ()=>{
            const p = through(bad(n, "a"));
            return await Promise.all([
                p,
                bad(n, "b")
            ]);
        });
        await show(`outer ${n}`, async ()=>{
            const p = outer(outer(work(n, "a")));
            return await Promise.all([
                p,
                bad(1, "b")
            ]);
        });
        await show(`field ${n}`, async ()=>{
            const job = new Job(n);
            return await Promise.all([
                job.running,
                bad(0, "b")
            ]);
        });
    }
    await show("two", async ()=>{
        const p = work(2, "a");
        const q = goesOn(4);
        return await Promise.all([
            p,
            q,
            bad(0, "b"),
            work(3, "c")
        ]);
    });
    await show("nested", async ()=>{
        const p = work(3, "a");
        const all = async ()=>await Promise.all([
                p,
                bad(1, "b")
            ]);
        const q = all();
        return await Promise.all([
            q,
            bad(0, "c")
        ]);
    });
    await show("never", async ()=>{
        const p = never();
        return await Promise.all([
            p,
            bad(0, "b")
        ]);
    });
    await show("a timer", async ()=>{
        const p = timed(1);
        return await Promise.all([
            p,
            bad(0, "b")
        ]);
    });
    const late = timed(2);
    log = [];
    try {
        await Promise.all([
            late,
            bad(0, "b")
        ]);
    } catch  {}
    while(log.length < 4){
        await new Promise((done)=>{
            setTimeout(done, 1);
        });
    }
    console.log(log.join(", "));
}
main();
