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
await Promise.all([
    after(1),
    word(),
    bad(11)
]).catch((e)=>console.log(msg(e)));
await Promise.all([
    5,
    after(1),
    bad(12)
]).catch((e)=>console.log(msg(e)));
await Promise.all([
    Promise.allSettled([
        bad(1)
    ]),
    bad(15)
]).catch((e)=>console.log(msg(e)));
