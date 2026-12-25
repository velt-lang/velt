let log = [];
const say = (e)=>e instanceof Error ? e.message : String(e);
async function ok(n, v = 0) {
    for(let i = 0; i < n; i++){
        await null;
    }
    return v;
}
async function bad(n, m) {
    for(let i = 0; i < n; i++){
        await null;
    }
    throw new Error(m);
}
function later(n, m) {
    return new Promise((_, no)=>{
        ok(n).then(()=>{
            no(new Error(m));
        });
    });
}
function fine(n, v) {
    return new Promise((yes)=>{
        ok(n).then(()=>{
            yes(v);
        });
    });
}
async function caught(n) {
    try {
        return await later(n, "inner");
    } catch  {
        return 5;
    }
}
async function thrower(n, m) {
    return await later(n, m);
}
function wr(m) {
    const w = Promise.withResolvers();
    return {
        p: w.promise,
        no: (e)=>{
            w.reject(e);
        }
    };
}
async function t(n, f) {
    try {
        log.push(n + ":" + JSON.stringify(await f()));
    } catch (e) {
        log.push(n + "!" + say(e));
    }
}
async function main() {
    for(let a = 0; a < 4; a++){
        for(let b = 0; b < 8; b++){
            log = [];
            await t("lb", ()=>Promise.all([
                    later(a, "l"),
                    bad(b, "b")
                ]));
            await t("bl", ()=>Promise.all([
                    bad(b, "b"),
                    later(a, "l")
                ]));
            await t("fb", async ()=>await Promise.all([
                    fine(a, 1),
                    bad(b, "b")
                ]));
            await t("llb", async ()=>await Promise.all([
                    later(a, "l1"),
                    later(a, "l2"),
                    bad(b, "b")
                ]));
            await t("lfb", async ()=>await Promise.all([
                    later(a, "l"),
                    fine(a, 2),
                    bad(b, "b")
                ]));
            await t("cb", async ()=>await Promise.all([
                    caught(a),
                    bad(b, "b")
                ]));
            await t("tb", async ()=>await Promise.all([
                    thrower(a, "t"),
                    bad(b, "b")
                ]));
            await t("ll", async ()=>await Promise.all([
                    later(a, "x"),
                    later(b, "y")
                ]));
            await t("held", async ()=>{
                const p = later(a, "h");
                return await Promise.all([
                    p,
                    bad(b, "b")
                ]);
            });
            await t("wr", async ()=>{
                const w = wr("w");
                ok(a).then(()=>{
                    w.no(new Error("w"));
                });
                return await Promise.all([
                    w.p,
                    bad(b, "b")
                ]);
            });
            await t("mix", async ()=>await Promise.all([
                    later(a, "l"),
                    bad(b, "b"),
                    Promise.resolve("s"),
                    ok(b)
                ]));
            await t("nest", async ()=>await Promise.all([
                    Promise.all([
                        later(a, "n")
                    ]),
                    bad(b, "b")
                ]));
            await t("race", async ()=>await Promise.all([
                    Promise.race([
                        later(a, "r")
                    ]),
                    bad(b, "b")
                ]));
            await t("lbs", async ()=>{
                const r = await Promise.all([
                    later(a, "l").catch((e)=>"c" + say(e)),
                    bad(b, "b").catch((e)=>"d" + say(e))
                ]);
                return r;
            });
            console.log(a, b, log.join(" "));
        }
    }
}
main();
