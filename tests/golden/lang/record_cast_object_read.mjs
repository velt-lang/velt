function area(r) {
    const s = r;
    return s.w * s.h;
}
const { w } = { w: 1, h: 2 };
console.log(area({ w: 3, h: 4 }), w);
function sum(o, n) {
    let t = 0;
    for (let i = 0; i < n; i++)
        t += i * o.scale + (o.shift ?? 1);
    return t;
}
const filled = {};
for (const [k, v] of [["scale", 2], ["shift", 3]])
    filled[k] = v;
const opts = filled;
console.log(sum(opts, 10));
const kept = [];
function make(n) {
    const r = {};
    r["scale"] = n;
    kept.push(r);
}
make(1);
make(2);
console.log(kept.map((k) => k.scale));
// A record a function makes, one beside a function that writes to another, one in a module
// constant that a function reads, and a converted field read down to a number.
function parse(s) {
    const r = {};
    for (const kv of s.split(",")) {
        const [k, v] = kv.split("=");
        r[k] = Number(v);
    }
    return r;
}
const parsed = parse("scale=2,shift=3");
const counts = {};
function count(k) {
    counts[k] = (counts[k] ?? 0) + 1;
}
count("a");
const plain = { scale: 4 };
const asOpts = plain;
count("a");
function use() {
    return sum(asOpts, 3);
}
console.log(sum(parsed, 10), use(), Object.keys(counts));
const nested = { a: { z: 1 } };
const read = nested;
console.log(read.a.z + (read.a.y ?? 1));
export {};
