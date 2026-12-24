// A frozen array's write raises Node's `TypeError` to a `try` of its own function (#3513) and to one
// of a caller (#5594).
function record(log, line) {
  log.push(line);
}

const log = ["start"];
Object.freeze(log);
try {
  record(log, "more");
  console.log("written");
} catch (e) {
  console.log("caught in the caller", (e).message);
}
console.log("after", log);
