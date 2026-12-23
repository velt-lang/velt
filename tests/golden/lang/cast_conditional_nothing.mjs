// check: no leaks
// `(c ? x : undefined) as T` (#5993): the conditional is a `T | undefined`, which the cast
// narrows; the same for `null`, `??`, `||` and nested conditionals.
function first(xs) {
    return (xs.length > 0 ? xs[0] : undefined);
}
function last(xs) {
    return (xs.length == 0 ? null : xs[xs.length - 1]);
}
console.log(first([1, 2]), first(["s"]), last([1, 2]), last(["a", "b"]));
// A `T` that allows the nothing keeps it.
const none = [];
console.log(first(none));
function point(k) {
    return (k == 0 ? undefined : k == 1 ? { x: 1 } : k == 2 ? { x: 2, tag: "t", f: (n) => n * 2 } : null);
}
const p = point(2);
console.log(point(1).x, p.x, p.tag, p.f(4));
class Item {
    name;
    constructor(name) {
        this.name = name;
    }
}
const items = [new Item("a"), new Item("b")];
const item = (items.length > 1 ? items[1] : undefined);
item.name = "c";
console.log(items[1].name, item === items[1]);
const n = items.length;
const list = (n > 1 ? [] : undefined);
list.push("z");
const pair = (n > 1 ? [1, "a"] : null);
const len = (n > 1 ? (s) => s.length : undefined);
const num = (n > 1 ? (n > 2 ? 3 : 2) : null);
const either = (n > 1 ? "s" : null);
console.log(list.length, pair[1], len("four"), num, either);
const m = new Map([["k", item]]);
const found = (m.get("k") ?? null);
const text = n > 1 ? "q" : null;
console.log(found.name, (text || undefined));
// The other nothing is ruled out, the target's own stays.
const kept = (n > 1 ? null : undefined);
console.log(kept, (n > 1 ? undefined : "x"));
// A `void` is an `undefined`: nothing to rule out.
function nothing(c) {
    return (c ? undefined : undefined);
}
nothing(true);
function plain(u) {
    return u;
}
plain(undefined);
// SignalX's fetch handler.
function handler(run) {
    return async (path, ...rest) => {
        const platform = (rest.length > 0 ? rest[0] : undefined);
        return await run(platform, path);
    };
}
const h = handler(async (q, path) => `${path} ${q ?? "none"}`);
console.log(await h("/a", "node"), await h("/b"));
export {};
