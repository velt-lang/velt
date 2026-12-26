// A promise given where an `R | Promise<R>` is expected is awaited when `R` is `unknown` too
// (#5777): it is the union's promise, not a value of the `unknown` beside it.
async function run(f) {
    return await f();
}
async function direct(f) {
    return f();
}
async function value(r) {
    const v = await r;
    return v;
}
async function each(xs) {
    const out = [];
    for (const x of xs) {
        out.push(await x);
    }
    return out;
}
async function* yields(xs) {
    for (const x of xs) {
        yield x;
    }
}
class Queue {
    async run(f) {
        return await f();
    }
}
const show = (x) => (x instanceof Promise ? "a promise" : String(x));
async function four() {
    return 4;
}
async function main() {
    console.log(show(await run(async () => 4)));
    try {
        console.log(show(await run(async () => { throw new Error("no"); })));
    }
    catch (e) {
        console.log("caught", e.message);
    }
    console.log(show(await run(async () => { })));
    console.log(show(await run(() => Promise.resolve(5))));
    console.log(show(await run(four)), show(await run(() => 6)));
    console.log(show(await direct(async () => "direct")));
    console.log(show(await new Queue().run(async () => 7)));
    // The type argument written.
    console.log(show(await run(async () => 8)));
    console.log(show(await value(Promise.resolve(9))), show(await value("v")));
    const any = await value(Promise.resolve([10]));
    console.log(any.length, any[0]);
    const late = value(Promise.resolve(11));
    console.log(show(await late));
    const o = await value(Promise.resolve([12]));
    console.log(show(o));
    const numbers = Promise.resolve([20]);
    const objects = numbers;
    console.log(show(await objects));
    // Beside other members and in arrays.
    const mixed = await run(async () => "mixed");
    console.log(show(mixed));
    console.log((await each([Promise.resolve(13), 14, "x"])).map(show).join(" "));
    for await (const v of yields([Promise.resolve(15), 16])) {
        console.log(show(v));
    }
    // A rejection is caught where the promise is awaited.
    try {
        await value(Promise.reject(new TypeError("rejected")));
    }
    catch (e) {
        console.log(e.name, e.message);
    }
    // The same object.
    const list = [1];
    const back = await value(Promise.resolve(list));
    list.push(2);
    console.log(back === list, String(back));
}
main();
