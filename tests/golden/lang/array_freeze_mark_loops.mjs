// Node twin of array_freeze_mark_loops.velt (#3513): prints array_freeze_mark_loops.out.
"use strict";
// Loops writing arrays of a type the program freezes (#3513): the frozen test is made once in
// front of a loop that can't freeze anything (`--release`), and stays in a loop that freezes the
// array, itself or through a call, so the writes after the freeze throw, as in Node. Each `try`
// is in the function of its write.
const table = [1, 2, 3];
Object.freeze(table);
function scale(xs, k) {
    try {
        for (let i = 0; i < xs.length; i++) {
            xs[i] = xs[i] * k;
        }
    }
    catch (e) {
        return `table ${e.message}`;
    }
    let s = 0;
    for (const x of xs) {
        s += x;
    }
    return `${s}`;
}
const open = [];
for (let i = 0; i < 1000; i++) {
    open.push(i);
}
console.log(scale(open, 2), open.length);
function freezeAt(xs, at, i) {
    if (i === at) {
        Object.freeze(xs);
    }
}
function writeAll(xs, at, viaCall) {
    let done = 0;
    for (let i = 0; i < xs.length; i++) {
        if (viaCall) {
            freezeAt(xs, at, i);
        }
        else if (i === at) {
            Object.freeze(xs);
        }
        const before = done;
        try {
            xs[i] = -1;
            done++;
        }
        catch (e) {
            return `${before} then ${e.message}`;
        }
    }
    return `${done}`;
}
console.log(writeAll([1, 2, 3, 4, 5], 2, false));
console.log(writeAll([1, 2, 3, 4, 5], 3, true));
console.log(writeAll([1, 2, 3], 9, false));
console.log(scale(table, 2));
function grow(xs, n) {
    try {
        for (let i = 0; i < n; i++) {
            xs.push(i);
        }
    }
    catch (e) {
        return `grow ${e.message}`;
    }
    return `${xs.length}`;
}
console.log(grow([], 5000));
console.log(grow(table, 1));
console.log(JSON.stringify(table), Object.isFrozen(table));
