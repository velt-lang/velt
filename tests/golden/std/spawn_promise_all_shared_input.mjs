// `spawn` is Velt's own: it runs the promise on another task, which Node has only one of.
const spawn = (p) => p;

async function v(n) {
    await null;
    return n;
}
async function now(n) {
    return n;
}
async function uses(i) {
    const p = v(i);
    const all = spawn(Promise.all([
        v(1),
        p
    ]));
    const own = await p;
    const both = await all;
    const done = await spawn(Promise.all([
        now(i),
        now(2)
    ]));
    const mixed = await spawn(Promise.all([
        now(i),
        v(3),
        Promise.all([
            v(4),
            now(5)
        ]).then((x)=>x.length)
    ]));
    const none = await spawn(Promise.all([]));
    const q = now(i);
    const late = spawn(Promise.all([
        q,
        q,
        v(6)
    ]));
    return own + both[1] + done[0] + mixed[2] + none.length + await q + (await late)[1];
}
async function main() {
    let sum = 0;
    for(let round = 0; round < 10; round++){
        const tasks = [];
        for(let i = 0; i < 20; i++){
            tasks.push(spawn(uses(i)));
        }
        for (const t of tasks){
            sum += await t;
        }
    }
    console.log("sum", sum);
}
await main();
