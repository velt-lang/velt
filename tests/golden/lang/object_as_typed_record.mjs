// check: no leaks
// An object of an object literal type where a `Record<string, V>` is expected, or spread into one,
// when each of its properties is a `V`: the record is the one object, so writes through either
// name reach the other, and the spread is a copy.
const NO_STORE = { "cache-control": "no-store" };
function show(h) {
    if (h === undefined) {
        return "none";
    }
    return Object.entries(h).map(([k, v]) => `${k}=${v}`).join("&");
}
function reply(status, headers) {
    return { status, headers: { "x-id": "1", ...headers } };
}
console.log(show(NO_STORE), show(undefined));
console.log(reply(200, NO_STORE), reply(404));
console.log({ status: 1, headers: NO_STORE });
const spread = { age: "1", ...NO_STORE, vary: "accept" };
spread["cache-control"] = "changed";
console.log(spread, NO_STORE);
const res = new Response("x", { headers: { ...NO_STORE, "x-a": "b" } });
console.log(res.headers.get("cache-control"), res.headers.get("x-a"));
console.log(new Response("x", { headers: NO_STORE }).headers.get("cache-control"));
// One object under two types.
const point = { x: 1, y: 2 };
const byName = point;
byName.x = 5;
byName["y"]++;
point.y *= 2;
console.log(point, byName, byName === point, "x" in byName, byName.z);
let sum = 0;
for (const k in byName) {
    sum += byName[k];
}
console.log(sum, Object.keys(byName), Object.values(byName));
// Values that are objects are shared, also by the spread.
const lists = { a: [1], b: [2, 3] };
const all = lists;
const copy = { ...lists, c: [] };
all.a.push(9);
copy.b.push(8);
console.log(lists, copy);
// A union of values, a property that may be missing, a condition, an integer key.
const mixed = { n: 1, s: "s" };
const either = mixed;
console.log(Object.keys(either).map((k) => typeof either[k]));
const full = { name: "Ada", nick: "A" };
const short = { name: "Bo" };
console.log(show(full), show(short));
function pick(on) {
    return on ? NO_STORE : {};
}
console.log(pick(true), pick(false));
const numbered = { 2: "two", 1: "one" };
const rec = { z: "z", ...numbered };
console.log(rec);
let made = 0;
function make() {
    made++;
    return { a: `a${made}`, b: "b" };
}
const once = { ...make(), c: "c" };
console.log(once, made);
export {};
