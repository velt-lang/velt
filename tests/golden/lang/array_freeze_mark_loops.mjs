// Node twin of array_freeze_mark_loops.velt (#3513): prints array_freeze_mark_loops.out.
// Loops writing arrays of a type the program freezes (#3513): the frozen test is made once in
// front of a loop that can't freeze anything (`--release`), and stays in a loop that freezes the
// array, itself or through a call, so the writes after the freeze throw, as in Node.
const table = [1, 2, 3];
Object.freeze(table);
function scale(xs, k) {
    for (let i = 0; i < xs.length; i++) {
        xs[i] = xs[i] * k;
    }
    let s = 0;
    for (const x of xs) {
        s += x;
    }
    return s;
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
        try {
            xs[i] = -1;
            done++;
        }
        catch (e) {
            return `${done} then ${e.message}`;
        }
    }
    return `${done}`;
}
console.log(writeAll([1, 2, 3, 4, 5], 2, false));
console.log(writeAll([1, 2, 3, 4, 5], 3, true));
console.log(writeAll([1, 2, 3], 9, false));
try {
    scale(table, 2);
}
catch (e) {
    console.log("table", e.message);
}
function grow(xs, n) {
    for (let i = 0; i < n; i++) {
        xs.push(i);
    }
    return xs.length;
}
console.log(grow([], 5000));
try {
    grow(table, 1);
}
catch (e) {
    console.log("grow", e.message);
}
console.log(JSON.stringify(table), Object.isFrozen(table));
export {};
