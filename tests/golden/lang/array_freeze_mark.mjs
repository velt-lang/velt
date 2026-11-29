// Node twin of array_freeze_mark.velt (#3513): prints array_freeze_mark.out.
const writes = [
    ["a[0] = 9", [1, 2, 3], (a) => { a[0] = 9; }],
    ["a[5] = 9", [1, 2, 3], (a) => { a[5] = 9; }],
    ["a[0] += 1", [1, 2, 3], (a) => { a[0] += 1; }],
    ["a[1]++", [1, 2, 3], (a) => { a[1]++; }],
    ["a.length = 0", [1, 2, 3], (a) => { a.length = 0; }],
    ["push(4)", [1, 2, 3], (a) => { a.push(4); }],
    ["push()", [1, 2, 3], (a) => { a.push(); }],
    ["pop()", [1, 2, 3], (a) => { a.pop(); }],
    ["pop() of []", [], (a) => { a.pop(); }],
    ["shift()", [1, 2, 3], (a) => { a.shift(); }],
    ["shift() of [5]", [5], (a) => { a.shift(); }],
    ["unshift(0)", [1, 2, 3], (a) => { a.unshift(0); }],
    ["unshift()", [1, 2], (a) => { a.unshift(); }],
    ["unshift(1, 2) of []", [], (a) => { a.unshift(1, 2); }],
    ["splice(0, 1)", [1, 2, 3], (a) => { a.splice(0, 1); }],
    ["splice(0, 0)", [1, 2, 3], (a) => { a.splice(0, 0); }],
    ["splice(1, 0, 9)", [1, 2], (a) => { a.splice(1, 0, 9); }],
    ["splice(2, 0, 9)", [1, 2], (a) => { a.splice(2, 0, 9); }],
    ["splice(2, 1)", [1, 2, 3], (a) => { a.splice(2, 1); }],
    ["splice(0, 1, 9)", [1, 2, 3], (a) => { a.splice(0, 1, 9); }],
    ["splice(0, 2, 9)", [1, 2, 3], (a) => { a.splice(0, 2, 9); }],
    ["splice(1, 1, 8, 9)", [1, 2, 3], (a) => { a.splice(1, 1, 8, 9); }],
    ["splice(1)", [1, 2, 3], (a) => { a.splice(1); }],
    ["splice(-1, 1)", [1, 2, 3], (a) => { a.splice(-1, 1); }],
    ["sort()", [3, 1, 2], (a) => { a.sort(); }],
    ["sort() of [5]", [5], (a) => { a.sort(); }],
    ["reverse()", [1, 2], (a) => { a.reverse(); }],
    ["reverse() of [5]", [5], (a) => { a.reverse(); }],
    ["fill(0)", [1, 2, 3], (a) => { a.fill(0); }],
    ["fill(0, 1)", [1, 2], (a) => { a.fill(0, 1); }],
    ["fill(0, 2)", [1, 2], (a) => { a.fill(0, 2); }],
    ["fill(0, -1)", [1, 2, 3], (a) => { a.fill(0, -1); }],
    ["copyWithin(0, 1)", [1, 2, 3], (a) => { a.copyWithin(0, 1); }],
    ["copyWithin(0, 2)", [1, 2], (a) => { a.copyWithin(0, 2); }],
    ["copyWithin(1, 0)", [1, 2, 3], (a) => { a.copyWithin(1, 0); }],
    ["copyWithin(2, 0, 1)", [1, 2, 3, 4], (a) => { a.copyWithin(2, 0, 1); }],
];
for (const [what, init, write] of writes) {
    const a = init.slice();
    Object.freeze(a);
    try {
        write(a);
        console.log(what, "writes nothing", JSON.stringify(a));
    }
    catch (e) {
        console.log(what, e instanceof TypeError, e.message, JSON.stringify(a));
    }
}
// Not frozen: the same type, written as before.
const open = [1, 2, 3];
open.push(4);
open[0] = 0;
open.sort((x, y) => y - x);
open.length = 3;
console.log(JSON.stringify(open), Object.isFrozen(open), Object.isSealed(open), Object.isExtensible(open));
const shut = [1];
Object.freeze(shut);
console.log(Object.isFrozen(shut), Object.isSealed(shut), Object.isExtensible(shut));
// The operands are evaluated before the write fails, and a comparator runs, as in Node.
function note(what, v) {
    console.log("evaluated", what);
    return v;
}
const xs = [3, 1, 2];
Object.freeze(xs);
const table = Object.freeze([10, 20]);
console.log(Object.isFrozen(table), table.length, table[1]);
const key = note("key", 0);
try {
    xs[key] = note("value", 9);
}
catch (e) {
    console.log(e.message);
}
try {
    xs.splice(note("start", 0), note("count", 1), note("item", 7));
}
catch (e) {
    console.log(e.message);
}
let compared = 0;
try {
    xs.sort((a, b) => {
        compared++;
        return a - b;
    });
}
catch (e) {
    console.log(compared > 0, e.message);
}
try {
    console.log(xs.reverse().join(","));
}
catch (e) {
    console.log("chained", e.message);
}
console.log(JSON.stringify(xs), Object.isFrozen(xs), xs.includes(2), xs.indexOf(1), [...xs].length);
// A field, a parameter and a generic function: the same mark.
class Bag {
    items = ["a"];
    add(s) {
        this.items.push(s);
    }
}
const bag = new Bag();
bag.add("b");
Object.freeze(bag.items);
try {
    bag.add("c");
}
catch (e) {
    console.log("field", e.message);
}
function fill(ys, v) {
    ys.fill(v);
}
try {
    fill(bag.items, "q");
}
catch (e) {
    console.log("parameter", e.message);
}
function setFirst(ys, v) {
    ys[0] = v;
}
try {
    setFirst(bag.items, "g");
}
catch (e) {
    console.log("generic", e.message);
}
const nums = [1, 2];
setFirst(nums, 5);
console.log(JSON.stringify(bag.items), JSON.stringify(nums));
// Freezing is shallow: the elements of a frozen array stay writable.
const rows = [[1], [2]];
Object.freeze(rows);
rows[0].push(5);
const objs = [{ k: 1 }];
Object.freeze(objs);
objs[0].k = 10;
try {
    rows.pop();
}
catch (e) {
    console.log("rows", e.message);
}
console.log(JSON.stringify(rows), JSON.stringify(objs), Object.isFrozen(objs[0]), Object.freeze(objs) === objs);
export {};
