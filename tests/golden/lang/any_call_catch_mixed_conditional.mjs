class E1 extends Error {
    code = 1;
}
class E2 extends Error {
    n = 2;
}
const v0 = ()=>{
    throw new E1("v");
};
const v1 = ()=>{
    throw new E2("w");
};
const q = (f)=>{
    f("i");
};
const held = {
    v0,
    v1,
    q
};
const run = (f)=>{
    try {
        f();
    } catch (e) {
        console.log("run", String(e instanceof E1 ? e.code : e instanceof E2 ? e.n : "?"));
    }
};
try {
    held.v0();
    console.log("ok");
} catch (e) {
    console.log("caught", e.message);
}
run(()=>q((s)=>{
        console.log(s);
    }));
run(()=>held.v1());
run(()=>held.v0());
