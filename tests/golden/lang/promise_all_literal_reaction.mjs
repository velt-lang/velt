// check: no leaks
// `await Promise.all([a, b])` with the array written in the call settles at the reaction of the
// input that settles last, beside a counter of microtasks: an input whose reaction is still queued
// is waited for, and one that settled without an entry of its own counts too (#5552).
async function okn(n, v) {
    for (let i = 0; i < n; i++) {
        await null;
    }
    return v;
}
async function ok(n) {
    await Promise.resolve(0);
    return n;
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
function mo() {
    return undefined;
}
function viaResolve(n, v) {
    return new Promise((r) => {
        okn(n, 0).then(() => r(v));
    });
}
const none = (v) => undefined;
let log = [];
function tick(n) {
    if (n === 0) {
        return;
    }
    Promise.resolve(0).then(() => {
        log.push("t" + n);
        tick(n - 1);
    });
}
// The array, and the microtask it came in.
async function show(name, f) {
    log = [];
    tick(12);
    try {
        log.push("[" + (await f()) + "]");
    }
    catch (e) {
        log.push("[" + String(e) + "]");
    }
    for (let i = 0; i < 14; i++) {
        await null;
    }
    console.log(name, log.join(" "));
}
async function main() {
    // The chain settles before the call's reaction runs, and its own reaction comes after that one.
    await show("chain to a missing promise, call", async () => {
        const r = await Promise.all([Promise.resolve(1).then((v) => 5).then((v) => mo()), ok(9)]);
        return String(r[0]) + " " + r[1];
    });
    await show("chain to undefined, call", async () => {
        const r = await Promise.all([Promise.resolve(1).then((v) => 5).then(none), ok(9)]);
        return String(r[0]) + " " + r[1];
    });
    await show("call, chain to undefined", async () => {
        const r = await Promise.all([ok(9), Promise.resolve(1).then((v) => 5).then(none)]);
        return r[0] + " " + String(r[1]);
    });
    await show("longer chain, call", async () => {
        const r = await Promise.all([
            Promise.resolve(1).then((v) => 5).then((v) => 5).then((v) => 5).then(none),
            okn(4, 2),
        ]);
        return String(r[0]) + " " + r[1];
    });
    await show("call, resolved later", async () => {
        const r = await Promise.all([oku(4), viaResolve(2, 4)]);
        return String(r[0]) + " " + r[1];
    });
    await show("call, caught", async () => {
        const r = await Promise.all([oku(3), rej(1).catch((e) => 3)]);
        return String(r[0]) + " " + r[1];
    });
    await show("caught, call, resolved later", async () => {
        const r = await Promise.all([rej(2).catch((e) => 3), okn(3, 9), viaResolve(1, 4)]);
        return r.join(" ");
    });
    // Late: an entry that is the last reaction.
    await show("chains", async () => {
        const r = await Promise.all([
            ok(1),
            okn(3, 8).then((v) => v),
            Promise.resolve(1).then((v) => 5).then((v) => 5).then((v) => 5).then((v) => 5),
        ]);
        return r.join(" ");
    });
    await show("resolved later, chain", async () => {
        const r = await Promise.all([viaResolve(2, 4), okn(2, 8).then((v) => v)]);
        return r.join(" ");
    });
    await show("variables", async () => {
        const a = new Promise((r) => {
            Promise.resolve(0).then((v) => 5).then(() => r(6));
        });
        const b = oku(2);
        const r = await Promise.all([a, b]);
        return r[0] + " " + String(r[1]);
    });
    await show("a rejection after a value", async () => {
        const r = await Promise.all([Promise.resolve(1).then((v) => 5).then(none), rej(2), okn(4, 1)]);
        return String(r[1]);
    });
    await show("calls", async () => {
        const r = await Promise.all([okn(3, 1), okn(1, 2)]);
        return r.join(" ");
    });
    const g = async (n) => {
        await null;
        return n;
    };
    await show("calls of a closure", async () => {
        const r = await Promise.all([g(1), okn(2, 2)]);
        return r.join(" ");
    });
    // Many of them at once.
    let sum = 0;
    const many = [];
    for (let i = 0; i < 500; i++) {
        many.push((async () => {
            const r = await Promise.all([Promise.resolve(i).then((v) => v + 1), okn(i % 5, 1)]);
            sum += r[0] + r[1];
        })());
    }
    await Promise.all(many);
    console.log(sum);
}
main();
