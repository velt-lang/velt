// A proxy whose target is an `A` converted from a `B`, tested with `in` and `Reflect.has`: the
// `A` is the `B` itself (a view), so the tests find "y" as Node does.
const b = { x: 1, y: 2 };
const a = b;
const pr = new Proxy(a, {});
console.log(Reflect.has(pr, "y"), "y" in pr, Object.keys(pr).length);
console.log(Reflect.has(pr, "z"), "z" in pr, a.x);
