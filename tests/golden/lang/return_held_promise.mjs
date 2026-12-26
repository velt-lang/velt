// check: no leaks
// An async function that returns or awaits a value of its type parameter waits for a promise held in
// it, as any returned promise (#6259): one in an `any` or `unknown`, one among a union's members, and
// one that may be missing.
async function id(r) {
    return r;
}
async function awaited(r) {
    return await r;
}
async function run(f) {
    const r = await f();
    return r;
}
async function guarded(r) {
    try {
        return r;
    }
    finally {
        log.push("finally");
    }
}
async function first(xs) {
    for (const x of xs) {
        if (x) {
            return x;
        }
    }
    return undefined;
}
async function pick(a, b, c) {
    return c ? a : b;
}
class Kept {
    held = new Map();
    async get(k, make) {
        const h = this.held.get(k);
        if (h !== undefined) {
            return h;
        }
        const v = make();
        this.held.set(k, v);
        return v;
    }
}
async function later(n) {
    await null;
    return n;
}
async function fails() {
    await null;
    throw new RangeError("no");
}
const maybe = (n) => (n > 0 ? later(n) : undefined);
let log = [];
function tick(n) {
    if (n > 0) {
        Promise.resolve(0).then(() => {
            log.push("t" + n);
            tick(n - 1);
        });
    }
}
async function main() {
    const x = later(1);
    console.log((await id(x)) + 1, await id(2), await id("s"), await id(null));
    const u = await id(later(3));
    console.log(u);
    const list = [1];
    console.log((await id(Promise.resolve(list))) === list);
    // Among the members of a union.
    const m = maybe(4) ?? 0;
    console.log(await id(m), await awaited(later(5)));
    // One that may be missing.
    console.log(await run(() => maybe(6)), await run(() => maybe(0)));
    console.log(await awaited(maybe(7)), await awaited(maybe(0)));
    // A promise type stays the promise it is typed as: awaited again, it gives the value.
    const p = maybe(8);
    console.log(await (await id(p)));
    console.log(await first([0, later(9)]), await first([0, 10]), await first([]));
    console.log(await pick(x, 11, true), await pick(12, 13, false));
    const c = new Kept();
    console.log(await c.get("a", () => later(14)), await c.get("a", () => 15));
    const d = new Kept();
    console.log(await d.get("a", () => 16), await d.get("a", () => 17));
    // A rejection is the function's.
    const bad = fails();
    try {
        await id(bad);
    }
    catch (e) {
        console.log(e instanceof RangeError, e.message);
    }
    // The microtask each comes in.
    tick(12);
    await id(Promise.resolve(1));
    log.push("held");
    await id(2);
    log.push("value");
    await id(3);
    log.push("number");
    await guarded(Promise.resolve(4));
    log.push("guarded");
    await null;
    console.log(log.join(" "));
}
main();
