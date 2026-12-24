// check: no leaks
// A `Promise.race` beside a promise that rejects with something else is converted to the array's
// element type. It settles in the microtask of its own reaction all the same (#6256): the winner, and
// the microtask it comes in, beside a counter.
async function okn(n, v) {
    for (let i = 0; i < n; i++) {
        await null;
    }
    return v;
}
async function rej(n) {
    for (let i = 0; i < n; i++) {
        await null;
    }
    throw new Error("r" + n);
}
class One extends Error {}

class Two extends Error {}

async function one(n) {
    await okn(n, 0);
    throw new One("one");
}

async function two(n) {
    await okn(n, 0);
    throw new Two("two");
}

let log = [];
function tick(n) {
    if (n > 0) {
        Promise.resolve(0).then(() => {
            log.push("t" + n);
            tick(n - 1);
        });
    }
}
async function show(name, f) {
    log = [];
    tick(9);
    try {
        log.push("[" + (await f()) + "]");
    }
    catch (e) {
        log.push("[" + e.message + "]");
    }
    for (let i = 0; i < 12; i++) {
        await null;
    }
    console.log(name, log.join(" "));
}
const five = () => Promise.resolve(5);
async function main() {
    await show("shared, any", async () => {
        const v = okn(1, 0);
        return await Promise.race([Promise.race([v, okn(2, 0)]), Promise.any([five(), v])]);
    });
    await show("any, race", async () => {
        return await Promise.race([Promise.any([five()]), Promise.race([okn(1, 0), okn(9, 0)])]);
    });
    await show("settled, any", async () => {
        return await Promise.race([Promise.race([okn(0, 0), okn(9, 0)]), Promise.any([five()])]);
    });
    await show("race, later any", async () => {
        return await Promise.race([Promise.race([okn(1, 0), okn(9, 0)]), Promise.any([okn(1, 5)])]);
    });
    await show("race, rejection", async () => {
        return await Promise.race([Promise.race([okn(2, 1), okn(9, 0)]), rej(3)]);
    });
    await show("rejection, race", async () => {
        return await Promise.race([rej(1), Promise.race([okn(1, 1), okn(9, 0)])]);
    });
    await show("in any", async () => {
        return await Promise.any([rej(1), Promise.race([okn(1, 1), okn(9, 0)])]);
    });
    await show("in all", async () => {
        const r = await Promise.all([Promise.race([okn(1, 1), okn(9, 0)]), rej(9).catch(() => 2)]);
        return r[0] + r[1];
    });
    await show("kept", async () => {
        const all = [Promise.race([okn(3, 1), okn(9, 0)]), rej(9)];
        await null;
        return await Promise.race(all);
    });
    // Its rejection is its own (each error a type of its own, so the first is converted).
    const settled = await Promise.allSettled([Promise.race([one(1), okn(3, 0)]), two(2)]);
    console.log(settled.map((s) => s.status).join(" "));
}
main();
