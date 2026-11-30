// Node twin of frozen_write_typed_throws.velt (#3513): prints frozen_write_typed_throws.out.
"use strict";
// A write of a type the program freezes adds nothing to what its function throws (#3513, #2623,
// owner decision q105): a `catch` of a function's own errors keeps their type (a server's
// command loop reading `e.detail`), a `throws MyError` function may write a frozen type, and
// a frozen write's `TypeError` goes to a `try` of the same function, as a call through `any`'s
// does (lang/any_not_fn_catch).
class CommandError extends Error {
    detail;
    constructor(message, detail) {
        super(message);
        this.detail = detail;
    }
}
const reserved = ["QUIT"];
Object.freeze(reserved);
const limits = { max: 2 };
Object.freeze(limits);
function run(log, name) {
    if (name === "") {
        throw new CommandError("ERR empty command", "empty");
    }
    if (log.length >= 3) {
        throw new CommandError("ERR log full", null);
    }
    log.push(name);
}
function execute(log, name) {
    try {
        run(log, name);
        return "+OK";
    }
    catch (e) {
        const detail = e.detail;
        return detail != null ? `-${detail}` : `-${e.message}`;
    }
}
function setMax(l, n) {
    if (n < 0) {
        throw new CommandError("ERR negative", null);
    }
    try {
        l.max = n;
    }
    catch (e) {
        console.log("setMax", e instanceof TypeError, e.message);
    }
}
const log = [];
console.log(execute(log, "GET"), execute(log, ""), execute(log, "SET"), execute(log, "DEL"));
console.log(execute(log, "PING"), log.join(","));
try {
    setMax(limits, -1);
}
catch (e) {
    console.log("caught", e.message);
}
setMax(limits, 5);
const open = { max: 1 };
setMax(open, 7);
try {
    reserved.push("EXIT");
}
catch (e) {
    console.log("reserved", e instanceof TypeError, e.message);
}
console.log(limits.max, open.max, reserved.join(","), Object.isFrozen(reserved));
