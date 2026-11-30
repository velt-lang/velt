// The Node twin of tests/golden/lang/stored_join_inline.velt; its .out is what Node 22 prints.
"use strict";
// check: no leaks
// `const ps = [g(a), g(b)]` used only by the next statement's `await Promise.all(ps)` is joined
// as the literal itself (#4098) where that is Node's order: each `g` runs to its end when called
// (no `await` in it), so the children run in array order, and a rejection rejects the join in
// array order after the others ran. The shapes that stay on the runtime join print Node's order
// too: a callee that awaits, an argument that is a call, the array read again, a statement
// between. Node's output: the TypeScript twin is stored_join_inline.mjs.
class Failed extends Error {
}
function log(s) {
    console.log(s);
    return 1;
}
async function g(name, x) {
    console.log("run " + name);
    if (x < 0) {
        throw new Failed(name);
    }
    return x;
}
async function f(name, x) {
    console.log("start " + name);
    await Promise.resolve(0);
    console.log("end " + name);
    return x;
}
async function joined(n) {
    const ps = [g("r1", n), g("r2", n)];
    return await Promise.all(ps);
}
async function main() {
    const a = "a";
    const ps = [g(a, 1), g("b", 2)];
    const rs = await Promise.all(ps);
    console.log(rs[0] + rs[1]);
    try {
        const qs = [g("c", -1), g("d", 3), g("e", 4)];
        await Promise.all(qs);
    }
    catch (e) {
        console.log("caught", e.message);
    }
    for (let i = 0; i < 2; i++) {
        const ts = [g("loop", i), g("loop2", i)];
        const us = await Promise.all(ts);
        console.log(us[0] + us[1]);
    }
    console.log((await joined(5)).length);
    // Not joined as the literal: a callee that awaits, a call in an argument, the array read
    // again, a statement between.
    const fs = [f("h", 1), f("i", 2)];
    console.log((await Promise.all(fs)).length);
    const vs = [g("j", log("arg j")), g("k", log("arg k"))];
    console.log((await Promise.all(vs)).length);
    const ws = [g("l", 1), g("m", 2)];
    const xs = await Promise.all(ws);
    console.log(xs.length, ws.length);
    const ys = [g("n", 1), g("o", 2)];
    console.log("between");
    console.log((await Promise.all(ys)).length);
}
main();
