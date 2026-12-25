// check: no leaks
// `await Promise.all([a, b])` where both reject in about the same microtask and something else reads
// one of them too: the error is that of the input that rejected first, in Node's microtask (#6412).
class Late extends Error {
}
async function bad(n, m) {
    for (let i = 0; i < n; i++) {
        await null;
    }
    throw new Error(m);
}
async function late(n, m) {
    for (let i = 0; i < n; i++) {
        await null;
    }
    throw new Late(m);
}
async function ok(n) {
    for (let i = 0; i < n; i++) {
        await null;
    }
    return n;
}
function through(p) {
    return p;
}
let log = [];
function tick(n) {
    if (n > 0) {
        Promise.resolve(0).then(() => {
            log.push(`t${n}`);
            tick(n - 1);
        });
    }
}
async function show(name, f) {
    log = [];
    tick(9);
    try {
        log.push(String(await f()));
    }
    catch (e) {
        log.push(e.message);
    }
    const at = log.join(" ");
    for (let i = 0; i < 12; i++) {
        await null;
    }
    console.log(name, at);
}
async function main() {
    await show("catch", async () => {
        const a = bad(3, "first");
        a.catch(() => 0);
        return await Promise.all([a, bad(3, "second")]);
    });
    await show("then", async () => {
        const a = bad(3, "first");
        a.then(() => 0, () => 1);
        return await Promise.all([bad(3, "second"), a]);
    });
    await show("finally", async () => {
        const a = bad(3, "first");
        a.finally(() => 0).catch(() => 0);
        return await Promise.all([ok(5), a, ok(1), bad(3, "second"), ok(2)]);
    });
    await show("alone", async () => {
        const a = bad(3, "first");
        return await Promise.all([a, bad(3, "second")]);
    });
    await show("two read", async () => {
        const a = bad(3, "first");
        const b = bad(3, "second");
        a.catch(() => 0);
        b.catch(() => 0);
        return await Promise.all([bad(3, "third"), b, a]);
    });
    await show("the call first", async () => {
        const a = bad(4, "second");
        a.catch(() => 0);
        return await Promise.all([a, bad(3, "first")]);
    });
    await show("fulfilled", async () => {
        const a = ok(3);
        a.then(() => 0);
        return await Promise.all([a, bad(3, "only")]);
    });
    await show("converted", async () => {
        const a = late(3, "first");
        a.catch(() => 0);
        return await Promise.all([a, bad(3, "second")]);
    });
    await show("a closure", async () => {
        const a = bad(3, "first");
        a.catch(() => 0);
        return await Promise.all([
            a,
            (async () => {
                await null;
                await null;
                await null;
                throw new Error("second");
            })(),
        ]);
    });
    await show("through a function", async () => {
        const a = bad(3, "first");
        a.catch(() => 0);
        return await Promise.all([bad(3, "second"), through(a)]);
    });
    await show("reject", async () => {
        const a = bad(3, "second");
        a.catch(() => 0);
        const b = new Promise((_, no) => {
            ok(1).then(() => no(new Error("first")));
        });
        return await Promise.all([b, a]);
    });
}
main();
export {};
