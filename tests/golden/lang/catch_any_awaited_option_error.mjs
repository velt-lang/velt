// Node twin of catch_any_awaited_option_error.velt: prints catch_any_awaited_option_error.out.
"use strict";
class LoadError extends Error {}
async function fail(n) {
    if (n.startsWith("bad")) throw new LoadError("no " + n);
    return n;
}
function nul(k) {
    return new Promise((res, rj) => {
        if (k === 0) rj(null);
        else res(k);
    });
}
async function viaJson(v, p) {
    try {
        console.log(JSON.stringify(v), await p);
    } catch (e) {
        console.log("json", e instanceof Error ? e.message : e, e instanceof LoadError, e === null);
    }
}
async function plain(p) {
    try {
        console.log("plain", await p);
    } catch (e) {
        console.log("plain", e instanceof Error ? e.message : e, e === null);
    }
}
async function main() {
    const v = { a: 1 };
    await viaJson(v, fail("bad-a"));
    await viaJson(v, nul(0));
    await viaJson(v, fail("good"));
    await viaJson(v, nul(2));
    await plain(fail("bad-b"));
    await plain(nul(0));
}
main();
