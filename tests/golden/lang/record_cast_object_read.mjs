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
export {};
