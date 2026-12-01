// The Node twin of tests/golden/lang/await_all_frame.velt; its .out is what Node 22 prints.
"use strict";
// check: no leaks
// `await Promise.all(ps)` of an array the program holds (#4098): the join's wrapper stays in
// the awaiting function's frame. Children that all settled when the join is made, one that
// waits, a rejection, an array still read after the call, and the order against another task's
// steps are Node's. Node's output: the TypeScript twin is await_all_frame.mjs.
class Failed extends Error {
}
async function now(v) {
    return v;
}
async function later(v) {
    await new Promise((r) => setTimeout(r, 1));
    return v * 10;
}
async function maybe(v) {
    if (v < 0) {
        throw new Failed("bad " + v);
    }
    return v;
}
function make(n) {
    const out = [];
    for (let i = 0; i < n; i++) {
        out.push(now(i));
    }
    return out;
}
async function ticker(log) {
    for (let i = 0; i < 3; i++) {
        log.push("tick " + i);
        await null;
    }
}
async function main() {
    const a = await Promise.all(make(3));
    console.log("settled", a.join(","));
    const b = await Promise.all([now(1), later(2), now(3)].slice());
    console.log("waited", b.join(","));
    const ok = [maybe(1), maybe(2)];
    console.log("fulfilled", (await Promise.all(ok)).join(","));
    const bad = [maybe(1), maybe(-2), maybe(3)];
    try {
        await Promise.all(bad);
        console.log("not reached");
    }
    catch (e) {
        console.log("rejected", e.message);
    }
    const kept = make(2);
    const k = await Promise.all(kept);
    console.log("kept", k.join(","), kept.length);
    const empty = [];
    console.log("empty", (await Promise.all(empty)).length);
    const log = [];
    const t = ticker(log);
    log.push("before");
    const r = await Promise.all(make(2));
    log.push("after " + r.join(","));
    await t;
    console.log(log.join(" | "));
}
main();
