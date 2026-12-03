// Node twin of array_freeze_mark_uncaught.velt (#3513): prints array_freeze_mark_uncaught.out.
// A write to a frozen array outside any `try` ends the program with Node's `TypeError`,
// uncaught (#3513).
function record(log, line) {
    log.push(line);
}
const log = [];
record(log, "start");
console.log(log.join(","));
Object.freeze(log);
record(log, "more");
console.log("not reached");
export {};
