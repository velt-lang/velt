// `spawn` is Velt's own: it runs the promise on another task, which Node has only one of.
const spawn = (p) => p;

async function make(kept, n) {
    const item = {
        n,
        tags: [
            "a"
        ]
    };
    kept.push(item);
    await null;
    return item;
}
function both(kept) {
    return Promise.all([
        make(kept, 1),
        make(kept, 2)
    ]);
}
function start(kept, how) {
    if (how === 0) {
        return spawn(Promise.all([
            make(kept, 1),
            make(kept, 2)
        ]));
    }
    if (how === 1) {
        const all = Promise.all([
            make(kept, 1),
            make(kept, 2)
        ]);
        return spawn(all);
    }
    return how === 2 ? spawn(both(kept)) : spawn([
        both(kept)
    ][0]);
}
async function uses(how) {
    const kept = [];
    const h = start(kept, how);
    await null;
    await null;
    await null;
    for(let i = 0; i < 1000; i++){
        kept[0].tags.push(`x${i}`);
        kept[1].tags = [
            `y${i}`,
            `z${i}`
        ];
    }
    const got = await h;
    return got[0].n * 10 + got[1].n + kept[0].tags.length + kept[1].tags.length;
}
async function main() {
    let sum = 0;
    for(let round = 0; round < 20; round++){
        const tasks = [];
        for(let i = 0; i < 16; i++){
            tasks.push(spawn(uses(i % 4)));
        }
        for (const t of tasks){
            sum += await t;
        }
    }
    console.log("sum", sum);
}
await main();
