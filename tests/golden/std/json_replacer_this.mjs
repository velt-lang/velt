// A replacer written `function (this: any, key, value)` is called with the object that holds the
// member as `this`, as in Node (#3943): the value itself under the key `""` in a new object, then
// each member with its object or array (what the replacer returned for it, when it replaced it).
// The Node twin is json_replacer_this.mjs.
class Point {
    x = 1;
    y = 2;
}
function keysOf(k, v) {
    if (k === "") {
        return v;
    }
    return typeof v === "object" && v !== null ? v : `${k}@${Object.keys(this).join("+")}`;
}
function sibling(k, v) {
    return k === "b" ? this.a * 10 : v;
}
function lengths(k, v) {
    return Array.isArray(this) ? `${k}/${this.length}` : v;
}
function rooted(k, v) {
    return k === "" ? { wrapped: Object.keys(this).length, own: "" in this } : v;
}
function replaced(k, v) {
    if (k === "inner") {
        return { swapped: true, n: 5 };
    }
    return k === "n" ? `n of ${this.swapped ? "the swap" : "the original"}` : v;
}
console.log(JSON.stringify({ a: 1, b: 2, nested: { c: 3, d: [4, 5] } }, keysOf));
console.log(JSON.stringify({ a: 7, b: 0 }, sibling));
console.log(JSON.stringify([1, [2, 3], { e: 4 }], lengths));
console.log(JSON.stringify(42, rooted));
console.log(JSON.stringify({ inner: { n: 1 }, n: 2 }, replaced));
console.log(JSON.stringify(new Point(), sibling), JSON.stringify([new Point()], keysOf));
