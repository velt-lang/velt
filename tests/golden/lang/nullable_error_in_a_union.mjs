// The Node twin of tests/golden/lang/nullable_error_in_a_union.velt; its .out is what Node 22 prints.
class Own extends Error {
    code = 3;
}
function made() {
    return (x)=>x;
}
const k = made();
async function giving(body, v, own) {
    await null;
    if (own) {
        await body();
    }
    throw v;
}
async function through(body, v, own) {
    return await giving(body, v, own);
}
function sync(body, v) {
    body();
    throw v;
}
const text = "s";
const none = undefined;
const empty = null;
const many = [
    "a",
    "b"
];
const failing = async ()=>{
    throw new Own("own");
};
console.log("then", await giving(async ()=>1, text, false).then(()=>"", (e)=>`${e}`));
console.log("then", await giving(async ()=>k(1), text, false).then(()=>"", (e)=>`${e}`));
console.log("then", await giving(async ()=>k(1), none, true).then(()=>"", (e)=>`${e}`));
console.log("then", await giving(async ()=>k(1), empty, false).then(()=>"", (e)=>`${e}`));
console.log("catch", await giving(async ()=>k(1), many, false).catch((e)=>e?.join()));
console.log("through", await through(async ()=>k(1), text, false).then(()=>"", (e)=>`${e}`));
try {
    await giving(async ()=>k(1), none, false);
} catch (e) {
    console.log("await", e);
}
for (const v of [
    text,
    none
]){
    for (const own of [
        false,
        true
    ]){
        try {
            await giving(failing, v, own);
        } catch (e) {
            console.log("await", e instanceof Own ? e.code : e);
        }
        console.log("then", await through(failing, v, own).then(()=>"", (e)=>`${e}`));
    }
}
const settled = await Promise.allSettled([
    giving(failing, many, true),
    giving(failing, many, false),
    giving(failing, empty, false)
]);
console.log(settled.map((r)=>r.status === "rejected" ? `${r.reason}` : "").join(" "));
for (const v of [
    text,
    none
]){
    for (const own of [
        false,
        true
    ]){
        try {
            sync(()=>{
                if (own) {
                    throw new Own("sync");
                }
            }, v);
        } catch (e) {
            console.log("sync", `${e}`);
        }
    }
}
