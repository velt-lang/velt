// A top-level variable whose initializer awaits, read and written by the functions, classes and closures of
// the file: each gets its value where it stands, as in Node.
class Res { n; tags; constructor(n) { this.n = n; this.tags = new Map([["k", n]]); } twice() { return this.n * 2; } }
async function mk (v, note = "") { await Promise.resolve(); if (note) console.log(note); return v; }
const order = [];
function log(s) { order.push(s); return s; }
const res = await mk(new Res(4), "made");
let total = await mk(10);
const comb = [await mk(1), ...(await mk([2, 3])), total].map((x) => x + 1);
const made = new Res(await mk(7)).twice() + (await mk(1));
const text = `${await mk("a")}-${await mk("b")}`;
const fn = await mk((x) => x * res.n);
const anyv = await mk({ deep: { list: [1, 2] } });
const opt = (await mk({ a: { b: 5 } }))?.a?.b ?? 0;
const first = log("first"); const second = await mk(log("second")); const third = log("third");
const unread = await mk(0, "side effect of one nobody reads");
function neverCalled() { return unread; }
function all() { total += res.twice(); return [res.n, res.tags.get("k"), total, comb.join(), made, text, fn(3), anyv.deep.list.length, opt, first, second, third].join(" "); }
function change() { res.n++; res.tags.set("z", 1); anyv.deep.list.push(3); return res.tags.size; }
console.log(all()); console.log(change()); console.log(all(), order.join());
class Uses { static base = res.n; own = total; get g() { return text; } }
console.log(Uses.base, new Uses().own, new Uses().g);
const nested = () => { const inner = () => made; return inner(); };
console.log(nested());
for (const x of comb) { if (x > 3) console.log("big", x, total > 0); }
async function later() { await Promise.resolve(); return text + total; }
console.log(await later(), await Promise.all([later(), later()]));
if (await mk(true)) { const local = await mk(3); console.log(local + res.n); }
