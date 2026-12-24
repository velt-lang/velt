const log = [];
async function ok(n) {
    await Promise.resolve(0);
    return n;
}
async function okn(n, v) {
    for (let i = 0; i < n; i++) {
        await null;
    }
    return v;
}
async function oku(n) {
    for (let i = 0; i < n; i++) {
        await null;
    }
    return undefined;
}
async function rej(n) {
    for (let i = 0; i < n; i++) {
        await null;
    }
    throw new Error("r" + n);
}
const chain = (n) => {
    let p = Promise.resolve(1);
    for (let i = 0; i < n; i++) {
        p = p.then((v) => 5);
    }
    return p.then((v) => undefined);
};
function tick(n) {
    if (n > 14) {
        return;
    }
    Promise.resolve(0).then(() => {
        log.push("t" + n);
        tick(n + 1);
    });
}
async function show(name, f) {
    tick(1);
    try {
        const r = await f();
        log.push(r === undefined ? "undefined" : JSON.stringify(r));
    }
    catch (e) {
        log.push(String(e));
    }
    for (let i = 0; i < 22; i++) {
        await null;
    }
    const at = log.findIndex((s) => !s.startsWith("t"));
    console.log(name, at, log[at]);
    log.length = 0;
}
async function main() {
    const a = Promise.resolve(1).then((v) => 5).then((v) => undefined);
    const q = ok(9);
    Promise.resolve(0).then(() => { }).then(() => { }).then(() => { });
    console.log(await Promise.race([a, q]));
    for (let n = 1; n < 5; n++) {
        await show("race " + n, async () => {
            const xs = [chain(n), okn(n + 1, 9)];
            return await Promise.race(xs);
        });
        await show("race literal " + n, async () => await Promise.race([chain(n), okn(n, 9), oku(n + 1)]));
        await show("any " + n, async () => {
            const xs = [rej(n), chain(n), okn(n + 1, 9)];
            return await Promise.any(xs);
        });
        await show("all " + n, async () => {
            const xs = [chain(n), Promise.resolve(3), ok(4)];
            return await Promise.all(xs);
        });
        await show("all later " + n, async () => {
            const xs = [okn(n, 7), chain(2), okn(n + 1, 9)];
            return await Promise.all(xs);
        });
        await show("all rejects " + n, async () => {
            const xs = [oku(n + 1), rej(n), chain(4)];
            return await Promise.all(xs);
        });
        await show("allSettled " + n, async () => {
            const xs = [chain(n), okn(n + 1, 2)];
            return (await Promise.allSettled(xs)).map((r) => r.status);
        });
    }
}
main();
