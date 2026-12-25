// check: no leaks
// An input of `await Promise.all([a, b])` that something else awaits too: the `all` goes on at the
// last of its own reactions, also when that input and the other one settle in the same microtask
// (#5552).
async function okn(n, v) {
    for (let i = 0; i < n; i++) {
        await null;
    }
    return v;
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
async function both(a, m) {
    await Promise.all([a, okn(m, 5)]);
    log.push("all");
}
async function run(n, m, other) {
    log = [];
    tick(8);
    const a = okn(n, 1);
    const b = both(a, m);
    const c = other === "then"
        ? a.then((v) => v)
        : other === "catch" ? a.catch((e) => 0) : a.finally(() => { });
    const d = other === "all" ? both(a, m) : null;
    await b;
    await c;
    if (d !== null) {
        await d;
    }
    for (let i = 0; i < 9; i++) {
        await null;
    }
    console.log(n, m, other, log.join(" "));
}
async function main() {
    for (let n = 1; n < 5; n++) {
        for (let m = 1; m < 5; m++) {
            for (const other of ["then", "catch", "finally", "all"]) {
                await run(n, m, other);
            }
        }
    }
}
main();
