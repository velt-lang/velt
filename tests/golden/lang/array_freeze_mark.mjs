// Node twin of array_freeze_mark.velt (#3513): prints array_freeze_mark.out.
"use strict";
const writes = [
    [
        "a[0] = 9",
        [1, 2, 3],
        (a) => {
            try {
                a[0] = 9;
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "a[5] = 9",
        [1, 2, 3],
        (a) => {
            try {
                a[5] = 9;
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "a[0] += 1",
        [1, 2, 3],
        (a) => {
            try {
                a[0] += 1;
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "a[1]++",
        [1, 2, 3],
        (a) => {
            try {
                a[1]++;
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "a.length = 0",
        [1, 2, 3],
        (a) => {
            try {
                a.length = 0;
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "push(4)",
        [1, 2, 3],
        (a) => {
            try {
                a.push(4);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "push()",
        [1, 2, 3],
        (a) => {
            try {
                a.push();
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "pop()",
        [1, 2, 3],
        (a) => {
            try {
                a.pop();
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "pop() of []",
        [],
        (a) => {
            try {
                a.pop();
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "shift()",
        [1, 2, 3],
        (a) => {
            try {
                a.shift();
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "shift() of [5]",
        [5],
        (a) => {
            try {
                a.shift();
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "unshift(0)",
        [1, 2, 3],
        (a) => {
            try {
                a.unshift(0);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "unshift()",
        [1, 2],
        (a) => {
            try {
                a.unshift();
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "unshift(1, 2) of []",
        [],
        (a) => {
            try {
                a.unshift(1, 2);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "splice(0, 1)",
        [1, 2, 3],
        (a) => {
            try {
                a.splice(0, 1);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "splice(0, 0)",
        [1, 2, 3],
        (a) => {
            try {
                a.splice(0, 0);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "splice(1, 0, 9)",
        [1, 2],
        (a) => {
            try {
                a.splice(1, 0, 9);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "splice(2, 0, 9)",
        [1, 2],
        (a) => {
            try {
                a.splice(2, 0, 9);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "splice(2, 1)",
        [1, 2, 3],
        (a) => {
            try {
                a.splice(2, 1);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "splice(0, 1, 9)",
        [1, 2, 3],
        (a) => {
            try {
                a.splice(0, 1, 9);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "splice(0, 2, 9)",
        [1, 2, 3],
        (a) => {
            try {
                a.splice(0, 2, 9);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "splice(1, 1, 8, 9)",
        [1, 2, 3],
        (a) => {
            try {
                a.splice(1, 1, 8, 9);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "splice(1)",
        [1, 2, 3],
        (a) => {
            try {
                a.splice(1);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "splice(-1, 1)",
        [1, 2, 3],
        (a) => {
            try {
                a.splice(-1, 1);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "sort()",
        [3, 1, 2],
        (a) => {
            try {
                a.sort();
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "sort() of [5]",
        [5],
        (a) => {
            try {
                a.sort();
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "reverse()",
        [1, 2],
        (a) => {
            try {
                a.reverse();
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "reverse() of [5]",
        [5],
        (a) => {
            try {
                a.reverse();
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "fill(0)",
        [1, 2, 3],
        (a) => {
            try {
                a.fill(0);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "fill(0, 1)",
        [1, 2],
        (a) => {
            try {
                a.fill(0, 1);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "fill(0, 2)",
        [1, 2],
        (a) => {
            try {
                a.fill(0, 2);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "fill(0, -1)",
        [1, 2, 3],
        (a) => {
            try {
                a.fill(0, -1);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "copyWithin(0, 1)",
        [1, 2, 3],
        (a) => {
            try {
                a.copyWithin(0, 1);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "copyWithin(0, 2)",
        [1, 2],
        (a) => {
            try {
                a.copyWithin(0, 2);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "copyWithin(1, 0)",
        [1, 2, 3],
        (a) => {
            try {
                a.copyWithin(1, 0);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
    [
        "copyWithin(2, 0, 1)",
        [1, 2, 3, 4],
        (a) => {
            try {
                a.copyWithin(2, 0, 1);
            }
            catch (e) {
                return e;
            }
            return null;
        },
    ],
];
for (const [what, init, write] of writes) {
    const a = init.slice();
    Object.freeze(a);
    const e = write(a);
    if (e === null) {
        console.log(what, "writes nothing", JSON.stringify(a));
    }
    else {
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
// (The `catch` reads only `const`s, as for a call through `any`: lang/any_not_fn_catch.)
const compared = { n: 0 };
const byValue = (a, b) => {
    compared.n++;
    return a - b;
};
try {
    xs.sort(byValue);
}
catch (e) {
    console.log(compared.n > 0, e.message);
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
    // (A `try` that moves a variable declared outside it, here `s`, needs a `catch` that ends
    // with `return` or `throw`, as for a call through `any`.)
    add(s) {
        try {
            this.items.push(s);
        }
        catch (e) {
            console.log("field", e.message);
            return;
        }
    }
}
const bag = new Bag();
bag.add("b");
Object.freeze(bag.items);
bag.add("c");
function fill(ys, v) {
    try {
        ys.fill(v);
    }
    catch (e) {
        console.log("parameter", e.message);
    }
}
fill(bag.items, "q");
function setFirst(ys, v) {
    try {
        ys[0] = v;
    }
    catch (e) {
        console.log("generic", e.message);
        return;
    }
}
setFirst(bag.items, "g");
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
