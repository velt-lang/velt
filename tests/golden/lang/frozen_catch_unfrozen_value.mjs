// Node twin of frozen_catch_unfrozen_value.velt (#4124): prints frozen_catch_unfrozen_value.out.
"use strict";
// A `push` onto an array that is never frozen, in a program that freezes another array of its
// type (so the push is tested for the mark), whose `catch` doesn't check with a `TypeError`
// (#4124's review): the program compiles and runs as on main and in Node; the catch is never
// reached.
const g = [1];
Object.freeze(g);
const h = [];
function range(x) {
    try {
        h.push(x);
        return "ok";
    }
    catch (e) {
        if (e instanceof RangeError)
            return "range";
        return "other";
    }
}
function text(x) {
    try {
        h.push(x);
        return "ok";
    }
    catch (e) {
        if (typeof e === "string")
            return e;
        return "other";
    }
}
class Log {
    lines = [];
}
function code(log, x) {
    try {
        log.lines.push(x);
        return log.lines.length;
    }
    catch (err) {
        const c = err.code;
        return c;
    }
}
function field(x) {
    try {
        h.push(x);
    }
    catch (e) {
        console.log("caught", e.code);
    }
    return h.length;
}
const frozenLog = new Log();
Object.freeze(frozenLog.lines);
console.log(range(1), text(2), h.length, g.length);
console.log(code(new Log(), 3), frozenLog.lines.length);
console.log(field(4));
