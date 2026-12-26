"use strict";
async function read(x) {
    const c = x.a;
    return c;
}
async function untyped(g) {
    await read(g).catch((e) => {
        console.log("untyped handler", String(e.nope), e.message);
        return 0;
    });
    try {
        await read(g);
    }
    catch (e) {
        console.log("untyped catch", String(e.nope), e.message);
    }
}
const target = { a: 1 };
const g = new Proxy(target, {
    get(o, k) {
        throw new Error("get " + String(k));
    },
});
async function main() {
    await read(g).catch((e) => {
        console.log("handler", String(e.nope), e.message);
        return 0;
    });
    try {
        await read(g);
    }
    catch (e) {
        console.log("catch", String(e.nope), e.message);
    }
    try {
        await read(g);
    }
    catch (e) {
        console.log("error", e.message, e instanceof RangeError);
    }
    await untyped(g);
}
main().then(() => console.log("end"));
