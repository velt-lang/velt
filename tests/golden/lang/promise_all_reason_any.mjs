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
function show(e) {
    return typeof e === "string" ? e : e.message + (e.code ?? "");
}
function msg(e) {
    const a = e;
    return show(a);
}
await Promise.all([
    after(1),
    bad(2)
]).catch((e)=>{
    const a = e;
    console.log(a.message);
});
await Promise.all([
    bad(3),
    after(1)
]).catch((e)=>console.log(e.message));
await Promise.all([
    bad(4),
    after(1),
    after(2)
]).catch((e)=>console.log(msg(e)));
await Promise.all([
    now(1),
    after(2),
    bad(5)
]).catch((e)=>console.log(msg(e), e instanceof Error));
await Promise.all([
    after(1),
    bad(6),
    late(7)
]).catch((e)=>console.log(msg(e)));
await Promise.all([
    after(1),
    late(8)
]).catch((e)=>console.log(show(e)));
await Promise.all([
    text(9),
    after(1),
    bad(10)
]).catch((e)=>console.log(msg(e)));
await Promise.all([
    Promise.any([
        now(20)
    ]),
    after(22),
    bad(13)
]).catch((e)=>{
    const a = e;
    console.log(a.message);
});
await Promise.all([
    Promise.race([
        after(1),
        bad(2)
    ]),
    bad(14)
]).catch((e)=>console.log(msg(e)));
await Promise.all([
    after(1),
    bad(16)
]).then((x)=>console.log(x), (e)=>{
    const a = e;
    console.log(a.message);
});
