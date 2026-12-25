const f = async (x)=>{
    if (x > 5) {
        throw new Error("big " + x);
    }
    return x;
};
async function g() {
    return 40;
}
async function all(ps) {
    const xs = await Promise.all(ps);
    return xs.reduce((a, b)=>a + b, 0);
}
async function main() {
    const r = await Promise.allSettled([
        f(9),
        f(1)
    ]);
    for (const x of r){
        console.log(x.status === "fulfilled" ? x.value : x.reason.message);
    }
    const ok = [
        f(1),
        f(2)
    ];
    console.log(await all(ok), await all([
        f(3),
        g()
    ]));
    try {
        console.log(await all([
            f(3),
            f(8)
        ]));
    } catch (e) {
        console.log("caught", e.message);
    }
    try {
        const v = await Promise.race([
            f(7),
            g()
        ]);
        console.log(v);
    } catch (e) {
        console.log("race", e.message);
    }
    const typed = [
        g(),
        g()
    ];
    console.log((await Promise.all(typed)).join());
    const first = [
        f(4)
    ][0];
    console.log(await first);
}
main();
