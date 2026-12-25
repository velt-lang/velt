// check: no leaks
// An async generator that yields a value of its type parameter waits for a promise held in it, as
// for any yielded promise: one in an `any` or `unknown`, one that may be missing, one from a
// callback, and one of a `yield*` over an array; its rejection is thrown at the `yield`. The yield
// type may be inferred (a generator function expression).
async function* one(r) {
    yield r;
}
async function* each(rs) {
    for (const r of rs) {
        try {
            yield r;
        }
        catch (e) {
            log.push(`caught ${String(e)}`);
        }
    }
}
async function* star(rs) {
    yield* rs;
}
async function* maybe(r) {
    yield r;
}
async function* map(ts, f) {
    for (const t of ts) {
        yield f(t);
    }
}
class Queue {
    items = [];
    async *[Symbol.asyncIterator]() {
        for (const t of this.items) {
            yield t;
        }
    }
}
const log = [];
async function collect(name, g) {
    const got = [];
    for await (const v of g) {
        got.push(JSON.stringify(v));
    }
    console.log(name, got.join(" "), log.splice(0).join(" "));
}
const x = Promise.resolve({ a: 1 });
const u = Promise.resolve("u");
await collect("any", one(x));
await collect("unknown", one(u));
await collect("number", one(2));
const mixed = [1, Promise.reject(new RangeError("no")), Promise.resolve([3])];
await collect("each", each(mixed));
await collect("strings", each(["a", "b"]));
const more = [Promise.resolve(1), 2];
await collect("star", star(more));
for await (const v of maybe(Promise.resolve(3))) {
    console.log("maybe", v);
}
for await (const v of maybe(undefined)) {
    console.log("missing", v);
}
await collect("callback", map([1, 2], (n) => Promise.resolve(n * 2)));
await collect("plain callback", map([1, 2], (n) => ({ n })));
const q = new Queue();
q.items.push(Promise.resolve("q"), 5);
for await (const v of q) {
    console.log("queue", v);
}
try {
    const bad = Promise.reject(new TypeError("out"));
    await collect("never", one(bad));
}
catch (e) {
    console.log(String(e));
}
// A promise nested in what is yielded is not waited for.
const list = [Promise.resolve(1)];
for await (const v of one(list)) {
    console.log(v[0] instanceof Promise);
}
// The yield type inferred.
const inferred = async function* (a, b, c) {
    yield a;
    yield b;
    yield c;
};
for await (const v of inferred(Promise.resolve(true), Promise.resolve(7), Promise.resolve("c"))) {
    console.log("inferred", v);
}
const sum = async function* (b) {
    yield b;
};
for await (const v of sum(Promise.resolve(1))) {
    console.log(v + 1);
}
export {};
