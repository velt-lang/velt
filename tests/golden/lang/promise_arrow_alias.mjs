// The Node twin of tests/golden/lang/promise_arrow_alias.velt; its .out is what Node 22 prints.
"use strict";
class Slow extends Error {
}
async function slow(n) {
    if (n > 5)
        throw new Slow(`slow ${n}`);
    return n;
}
async function run(body) {
    return await body();
}
async function given(body, n) {
    return await body(n);
}
async function step(body, n) {
    return await body(n);
}
async function numbers(body) {
    return await body();
}
async function all(steps) {
    const out = [];
    for (const s of steps)
        out.push(await s.run());
    return out;
}
async function maybe(s) {
    return s ? await s.run() : null;
}
async function show(name, result) {
    try {
        console.log(name, await result());
    }
    catch (e) {
        console.log(name, "caught", e instanceof Slow, e.message);
    }
}
async function main() {
    for (const n of [5, 6]) {
        await show("arrow", async () => String((await run(() => slow(n))) + 1));
        await show("written", async () => String(await run(() => slow(n))));
        await show("block", async () => {
            const r = await run(() => {
                const p = slow(n);
                return p;
            });
            return String(r + 1);
        });
        await show("either", async () => String(await run(() => (n > 5 ? slow(n) : 4))));
        await show("then", async () => String(await run(() => slow(n).then((x) => x + 1))));
        await show("function", async () => String((await given(slow, n)) + 1));
        await show("passed on", async () => String((await given((k) => slow(k), n)) + 1));
        await show("step", async () => String((await step(slow, n)) + 1));
        await show("numbers", async () => String(await numbers(() => slow(n))));
        await show("all", async () => (await all([{ run: () => slow(n) }, { run: () => 3 }])).join());
        await show("maybe", async () => String(await maybe({ run: () => slow(n) })));
    }
}
main();
