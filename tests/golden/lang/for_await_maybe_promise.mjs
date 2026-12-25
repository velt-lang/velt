// `for await` over values that are promises only sometimes: each promise is awaited, any other
// value (a `null` too) is itself.
class Source {
    *[Symbol.iterator]() {
        yield Promise.resolve(1);
        yield undefined;
    }
}
function* values() {
    yield null;
    yield Promise.resolve(8);
}
async function main() {
    const xs = [null, Promise.resolve(1)];
    for await (const x of xs) {
        console.log("null", x);
    }
    const ys = [4, Promise.resolve(5)];
    for await (const y of ys) {
        console.log("number", y);
    }
    const zs = [undefined, Promise.resolve()];
    for await (const z of zs) {
        console.log("void", z);
    }
    for await (const x of new Set(["a", Promise.resolve("b")])) {
        console.log("set", x);
    }
    const m = new Map([
        ["k", Promise.resolve(4)],
        ["j", null],
    ]);
    for await (const x of m.values()) {
        console.log("map", x);
    }
    for await (const x of values()) {
        console.log("generator", x);
    }
    for await (const x of new Source()) {
        console.log("iterable", x);
    }
    try {
        for await (const x of [null, Promise.reject(new Error("no"))]) {
            console.log("rejects", x);
        }
    }
    catch (e) {
        console.log(e.message);
    }
}
main();
