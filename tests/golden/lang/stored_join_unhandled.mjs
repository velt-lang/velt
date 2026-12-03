// The Node twin of tests/golden/lang/stored_join_unhandled.velt; its .out is what Node 22 prints.
"use strict";
// A stored array joined right away, as the literal (#4098), whose rejection nobody catches: the
// report names where the first rejecting child threw, as Node's stack does, not the `await`.
async function g(name, x) {
    console.log("run " + name);
    if (x < 0) {
        throw new Error("g " + name);
    }
    return x;
}
async function main() {
    await Promise.resolve(0);
    const one = 1;
    const bad = -1;
    const qs = [g("x", one), g("y", bad), g("z", bad)];
    await Promise.all(qs);
    console.log("not reached");
}
main();
