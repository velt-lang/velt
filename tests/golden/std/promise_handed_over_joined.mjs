// `sleep` is Velt's own; `spawn` runs the promise on another task, which Node has only one of.
// timing: the promises sleep before they settle or are lost, and main waits for those that settle.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const spawn = (p) => p;

function never() {
    return new Promise((_res)=>{});
}
async function later() {
    await sleep(1);
    return await never();
}
async function soon(v) {
    await sleep(2);
    return v;
}
async function item(id) {
    await sleep(1);
    return {
        id,
        tags: [
            `t${id}`,
            "x"
        ]
    };
}
async function lostItem() {
    await later();
    return {
        id: 0,
        tags: []
    };
}
async function fails() {
    await sleep(1);
    throw new Error("no");
}
async function one(p) {
    return await p;
}
let got = 0;
async function raced(p) {
    return await Promise.race([
        p
    ]);
}
async function settledAll(p) {
    return (await Promise.allSettled([
        one(p),
        later()
    ])).length;
}
async function timedOut(p) {
    const r = await Promise.race([
        p,
        soon(1)
    ]);
    got += r;
    return r + await p;
}
async function handedOn(p) {
    const q = one(p);
    void spawn(one(q));
    return await never();
}
async function awaitedTwice(p) {
    const again = async ()=>await p;
    return (await Promise.all([
        again(),
        again()
    ])).length;
}
async function anyOf(p) {
    const v = await Promise.any([
        p,
        fails(),
        soon(1)
    ]);
    got += v;
}
async function allOf(p, q) {
    const [a, b] = await Promise.all([
        p,
        q
    ]);
    got += a + b;
}
async function sends(i) {
    void spawn(raced(one(later())));
    void spawn(settledAll(one(later())));
    void spawn(timedOut(one(later())));
    void spawn(handedOn(one(later())));
    void spawn(awaitedTwice(one(later())));
    void spawn(anyOf(one(later())));
    void spawn(allOf(one(soon(1)), one(soon(1))));
    void spawn(Promise.all([
        one(later())
    ]));
    void spawn(Promise.all([
        one(later()),
        soon(1)
    ]));
    void spawn(Promise.all([
        lostItem(),
        item(i)
    ]));
    void spawn(Promise.all([
        Promise.race([
            later(),
            later()
        ]),
        soon(1)
    ]));
    return await never();
}
async function results(i) {
    const items = await spawn(Promise.all([
        item(i),
        item(i + 1)
    ]));
    const none = await spawn(Promise.all([]));
    let message = "";
    try {
        await spawn(Promise.all([
            soon(1),
            fails()
        ]));
    } catch (e) {
        message = e instanceof Error ? e.message : "?";
    }
    items[0].tags.push(message);
    return items[0].id + items[1].id + items[0].tags.length + none.length;
}
async function main() {
    for(let i = 0; i < 20; i++){
        void spawn(sends(i));
    }
    let sum = 0;
    for(let i = 0; i < 5; i++){
        sum += await results(i);
    }
    for(let k = 0; k < 500 && got < 80; k++){
        await sleep(1);
    }
    await sleep(5);
    console.log("got", got, "sum", sum);
}
await main();
