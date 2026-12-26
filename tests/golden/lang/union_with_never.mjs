// The Node twin of tests/golden/lang/union_with_never.velt; its .out is what Node 22 prints.
const spawn = (x)=>x;
class Own extends Error {
    code = 7;
    parts = [
        "a",
        "b"
    ];
}
class Other extends Error {
    other = "o";
}
function made() {
    let sum = 0;
    return (x)=>{
        sum += x;
        return sum;
    };
}
function throwing(n) {
    return (s)=>{
        if (n === 1) {
            throw new Other("other");
        }
        if (n === 2) {
            throw new RangeError("range");
        }
        return s.length;
    };
}
const k = made();
async function run(body, own) {
    if (own) {
        throw new Own("own");
    }
    return await body();
}
console.log("then", await run(async ()=>k(1), true).then((v)=>v, ()=>-1));
console.log("reason", await run(async ()=>k(1), true).then((v)=>v, (e)=>e.code));
console.log("catch", await run(async ()=>k(1), true).catch((e)=>e.parts.join()));
console.log("finally", await run(async ()=>k(1), true).finally(()=>{}).catch((e)=>`${e}`));
console.log("no error", await run(async ()=>k(1), false).then((v)=>v, ()=>-1));
const settled = await Promise.allSettled([
    run(async ()=>k(1), true),
    run(async ()=>k(1), false)
]);
console.log("allSettled", settled.map((r)=>r.status === "rejected" ? `${r.reason}` : `${r.value}`).join());
console.log("all", await Promise.all([
    run(async ()=>k(1), true)
]).then(()=>"", (e)=>`${e}`));
console.log("race", await Promise.race([
    run(async ()=>k(1), true)
]).catch((e)=>`${e}`));
console.log("any", await Promise.any([
    run(async ()=>k(1), true),
    run(async ()=>4, false)
]));
console.log("spawn", await spawn(run(async ()=>k(1), true)).then((v)=>v, ()=>-2));
const held = [
    run(async ()=>k(1), true)
];
console.log("held", await held[0].catch((e)=>`${e}`));
try {
    await run(async ()=>k(1), true);
} catch (e) {
    console.log("await", e.code);
}
for (const n of [
    0,
    1,
    2
]){
    const f = throwing(n);
    const shown = (own)=>run(async ()=>f("abc"), own).then((v)=>`${v}`, (e)=>`${e}`);
    console.log(n, await shown(false), await shown(true));
}
async function told(body, own) {
    try {
        return `${await run(body, own)}`;
    } catch (e) {
        return e instanceof Own ? `own ${e.code}` : `not own ${e}`;
    }
}
console.log(await told(async ()=>k(1), true), await told(async ()=>k(1), false));
function sync(body) {
    if (body() !== undefined) {
        throw new Own("sync");
    }
    return body();
}
function later(body) {
    return ()=>sync(body);
}
try {
    later(()=>k(1))();
} catch (e) {
    console.log(`${e}`, e instanceof Own ? e.code : e.other);
}
async function* each(body) {
    yield await body();
    throw new Own("each");
}
try {
    for await (const x of each(async ()=>throwing(0)("abcde"))){
        console.log("each", x);
    }
} catch (e) {
    console.log(`${e}`);
}
function first(ts, u) {
    return ts.length > 0 ? ts[0] : u;
}
class Slot {
    held;
    constructor(held){
        this.held = held;
    }
    text() {
        return `${this.held}`;
    }
}
const none = [];
console.log(first(none, "text").length, first(none, 5) + 1, first(none, [
    "x",
    "y"
]).join());
const slot = new Slot([
    "p",
    "q"
]);
console.log(slot.held.length, slot.text());
const nothing = null;
console.log(first(none, nothing) ?? "nothing");
const orNull = first;
console.log(orNull(none, "c"), orNull(none, undefined));
console.log(orNull(none, null), orNull(none, "d"));
