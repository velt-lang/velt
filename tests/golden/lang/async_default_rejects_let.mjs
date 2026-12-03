// Node twin of async_default_rejects_let.velt (#4084): prints async_default_rejects_let.out.
"use strict";
function boom() {
    throw new Error("boom");
}
async function f(x = boom()) {
    return x;
}
async function plain(x) {
    return x;
}
async function g(x) {
    if (x > 1) {
        throw new Error("big");
    }
    return x;
}
async function main() {
    let p = plain(1);
    p = f(2);
    console.log(await p);
    let q = plain(1);
    q = g(2);
    try {
        console.log(await q);
    }
    catch (e) {
        console.log("q rejected", e.message);
    }
    let r = plain(3);
    r = f();
    try {
        console.log(await r);
    }
    catch (e) {
        console.log("r rejected", e.message);
    }
}
main();
