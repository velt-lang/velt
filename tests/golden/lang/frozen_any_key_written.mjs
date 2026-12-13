// A write through `any` to a frozen object's field, with a key known only at run time, outside
// any `try`: Node's `TypeError` ends the program, uncaught (#2623).
const f = Object.freeze({ a: 1 });
const x = f;
const k = "a";
console.log("before");
x[k] = 2;
console.log("not reached", f.a);
