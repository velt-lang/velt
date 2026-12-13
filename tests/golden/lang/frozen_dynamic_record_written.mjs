// A write through a record of numbers that views a frozen object (#4809): the object keeps its
// frozen mark, which the record view's write tests, so Node's `TypeError` ends the program,
// uncaught.
const k = Object.freeze({ a: 1 });
const w = k;
console.log("before");
w["a"] = 2;
console.log("not reached", k.a);
