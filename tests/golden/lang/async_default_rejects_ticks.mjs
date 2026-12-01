// Node twin of async_default_rejects_ticks.velt (#4084): prints async_default_rejects_ticks.out.
"use strict";
function boom() {
    throw new Error("boom");
}
async function f(x = boom()) {
    return x;
}
async function bodyThrows(x) {
    throw new Error("body");
}
async function inner() {
    throw new Error("inner");
}
async function main() {
    Promise.resolve().then(() => console.log("tick A"));
    try {
        await f();
    }
    catch (e) {
        console.log("caught default", e.message);
    }
    Promise.resolve().then(() => console.log("tick B"));
    try {
        await bodyThrows(1);
    }
    catch (e) {
        console.log("caught body", e.message);
    }
    const p = f();
    p.catch((e) => console.log("p.catch", e.message));
    try {
        await inner();
    }
    catch (e) {
        console.log("inner rejected", e.message);
    }
    console.log("ok", await f(5));
}
function boom2() {
    throw new Error("boom");
}
async function f2(x = boom2()) {
    return x;
}
async function g(p = f2()) {
    return await p;
}
async function g3(p = f2()) {
    return await p;
}
async function more() {
    let p = f2(1);
    p = f2();
    p.catch((e) => console.log("p rejected", e.message));
    console.log(await g(f2(1)));
    try {
        await g();
    }
    catch (e) {
        console.log("rej", e.message);
    }
}
main()
    .then(() => more())
    .then(() => g3())
    .catch((e) => console.log("g3() rejected", e.message));
