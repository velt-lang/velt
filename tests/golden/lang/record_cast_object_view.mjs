const r = { p: 1 };
const o = r;
o.p = 5;
console.log(r.p, o.p, o === r, o === r);
r.p = 7;
o.s = 3;
o.p++;
o.s ??= 9;
console.log(r, o, r.s, "s" in r, Object.keys(o), JSON.stringify(o));
delete o.s;
r.z = "z";
console.log(r, o.s, "s" in o);
for (const k in o) {
    console.log(k);
}
const seen = new Map([[r, "the record"]]);
console.log(seen.get(o));
function scaled(flags) {
    const f = flags;
    f.scale = (f.scale ?? 0) + 1;
    return f.precision + ":" + f.scale;
}
const flags = { precision: 2, name: "a" };
console.log(scaled(flags), scaled(flags), flags);
const items = { a: { n: 1 } };
const some = items;
some.a.n = 5;
some.b = { n: 2 };
console.log(items, some.a === items.a);
const lists = { xs: [1] };
const list = lists;
list.xs.push(2);
list.xs = [...list.xs, 3];
console.log(lists, list.xs === lists.xs);
const fns = { inc: (x) => x + 1 };
const calls = fns;
calls.inc = (x) => x + 5;
console.log(fns.inc(2), calls.inc(2));
const modes = { mode: "on" };
const switched = modes;
if (switched.mode === "on") {
    switched.mode = "off";
}
console.log(modes);
const maybe = { p: null };
const kept = maybe;
kept.p = 4;
console.log(maybe);
// It outlives the function that made it, and is changed in one, in a closure and after an `await`.
function make() {
    const made = { p: 3 };
    const view = made;
    made.p = 4;
    return view;
}
const made = make();
const bump = () => {
    made.p *= 10;
};
bump();
async function later(f) {
    await null;
    f.p += 1;
}
await later(made);
await later(o);
console.log(made, r.p);
r.p = 100;
// Read once: nothing tells it from a copy.
const { p, s = 2 } = r;
console.log(p, s, flags.precision);
const pr = { a: 1, b: "z" };
const one = pr;
const two = pr;
console.log(one === two, one.b);
// Through a type parameter, a class's field, an element of an array, a variable given another.
function cast(x) {
    return x;
}
const counts = [{ n: 1 }, { n: 2, m: 0 }];
cast(counts[0]).n = 7;
class Counter {
    count;
    constructor(r) {
        this.count = r;
    }
    up() {
        this.count.n++;
        return this.count.n;
    }
}
console.log(new Counter(counts[0]).up(), counts[0].n);
counts.forEach((c) => {
    c.n *= 2;
});
let current = counts[0];
current = counts[1];
current.n = 0;
console.log(JSON.stringify(counts), current);
// The same where nothing in the program shows a copy, with fields that are all required.
const only = { w: 3, h: 4 };
const box = only;
console.log(box.w * box.h);
function late() {
    const r = { a: 1 };
    const seen = [];
    for (let i = 0; i < 3; i++) {
        r["a"] = i;
        seen.push(r);
    }
    console.log(seen.map((s) => s.a));
    const set = () => {
        r["a"] = 5;
    };
    const o = r;
    set();
    console.log(o.a);
    const u = r;
    u.a = 8;
    console.log(o.a);
}
late();
const shared = { a: 0 };
function again(n) {
    shared["a"] = n;
    return shared;
}
const first = again(1);
again(2);
console.log(first.a);
// By a key known only per instantiation.
function setKey(x, k, v) {
    x[k] = v;
}
const keyed = { p: 1, t: "x" };
setKey(keyed, "p", 5);
console.log(keyed["p"]);
// A record another function writes to while the result of the cast is held.
const global1 = { a: 1 };
const heldBy = [];
function touch() { global1["a"] = 7; return 0; }
function busy(r) { const o = r; touch(); return o.a; }
console.log(busy(global1));
function esc(r) { const o = r; return o; }
const escaped = esc(global1);
touch();
global1["a"] = 8;
console.log(escaped.a);
function esc2(r) { const o = r; heldBy.push(o); }
esc2(global1);
global1["a"] = 9;
console.log(heldBy[0].a);
async function wait(r) { const o = r; await null; return o.a; }
const waited = wait(global1);
global1["a"] = 10;
console.log(await waited);
function cb(r, f) { const o = r; f(); return o.a; }
console.log(cb(global1, () => { global1["a"] = 11; }));
function calm(r) { const o = r; let t = 0; for (let i = 0; i < 3; i++)
    t += o.a + Math.max(i, o.b ?? 0); return t; }
console.log(calm(global1));
// Two variables that hold one record, or are given another one.
function twoNames() { let r = { a: 1 }; const q = { a: 5 }; const o = r; const o2 = q; r = q; r["a"] = 6; console.log(o.a, o2.a); }
twoNames();
function filled2(n) { const r = {}; r["a"] = n; calls2.push(() => { r["a"] = 50 + n; }); return r; }
const calls2 = [];
const x1 = filled2(1);
const xo = x1;
calls2[0]();
console.log(xo.a);
const y = { a: 1 };
const yo = y;
const al = y;
al["a"] = 3;
console.log(yo.a);
function param1(p) { p["a"] = 70; }
param1(y);
console.log(yo.a);
{
    let r = { a: 1 };
    const q = { a: 5 };
    const swap = () => { r = q; };
    swap();
    const o = q;
    r["a"] = 12;
    console.log(o.a);
}
{
    const q = { a: 5 };
    const o = q;
    const set = () => { q["a"] = 13; };
    set();
    console.log(o.a);
}
{
    const q = { a: 5 };
    const n = Date.now() > 0 ? q : null;
    const z = n ?? {};
    const o = q;
    z["a"] = 14;
    console.log(o.a);
}
// A module constant that a function writes to, or reads after the record was written; records that
// reach the cast through functions and stay written to by others.
const held1 = { a: 1 };
const held1o = held1;
function setHeld() {
    held1o.a = 5;
}
setHeld();
held1["b"] = 6;
function readHeld() {
    return held1o.a + (held1o.b ?? 0);
}
console.log(held1["a"], readHeld(), held1o === held1);
const leaked = [];
function leak() {
    const r = { a: 1 };
    leaked.push(r);
    return r;
}
const fromLeak = leak();
leaked[0]["a"] = 9;
let currentR = { a: 1 };
const same = (r) => r;
const fromSame = same(currentR);
currentR["a"] = 8;
class Store {
    r = {};
    set(k, v) {
        this.r[k] = v;
    }
    get() {
        return this.r;
    }
}
const store = new Store();
store.set("a", 2);
const fromStore = store.get();
store.set("a", 3);
console.log(fromLeak.a, fromSame.a, fromStore.a);
export {};
