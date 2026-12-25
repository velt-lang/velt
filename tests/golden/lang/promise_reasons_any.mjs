class Late extends Error {
    code = 7;
}
async function now(n) {
    return n;
}
async function bad(n) {
    await null;
    throw new Error("e" + n);
}
async function late(n) {
    await null;
    throw new Late("l" + n);
}
async function text(n) {
    await null;
    throw "t" + n;
}
function after(n) {
    return new Promise((r)=>r(n));
}
function word() {
    return new Promise((r)=>r("w"));
}
function show(e) {
    return typeof e === "string" ? e : e.message + (e.code ?? "");
}
function msg(e) {
    const a = e;
    return show(a);
}
const kept = Promise.all([
    after(1),
    late(17),
    bad(18)
]);
let held = null;
await kept.catch((e)=>{
    held = e;
});
console.log(show(held));
await kept.catch((e)=>{
    throw e;
}).catch((e)=>console.log(msg(e)));
await kept.finally(()=>console.log("finally")).catch((e)=>console.log(msg(e)));
await Promise.race([
    late(19),
    after(1),
    bad(20)
]).then((x)=>console.log(x), (e)=>console.log(msg(e)));
await Promise.race([
    late(21),
    bad(22)
]).catch((e)=>console.log(msg(e)));
await Promise.any([
    bad(23),
    after(24)
]).then((x)=>console.log(x), (e)=>console.log(msg(e)));
await Promise.any([
    Promise.any([
        bad(25)
    ]),
    late(26)
]).catch((e)=>console.log(msg(e)));
for (const r of (await Promise.allSettled([
    after(1),
    bad(27),
    late(28)
]))){
    console.log(r.status, r.status === "rejected" ? msg(r.reason) : r.value);
}
await Promise.all([
    after(1),
    after(2)
]).then((x)=>console.log(x), (e)=>console.log(msg(e)));
for (const p of [
    after(1),
    bad(29)
]){
    await p.catch((e)=>{
        const a = e;
        console.log(a.message);
    });
}
try {
    await Promise.all([
        after(1),
        bad(30)
    ]);
} catch (e) {
    const a = e;
    console.log(a.message);
}
