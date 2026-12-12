// A write through a record view (`Record<string, any>` over an object) to a frozen object's
// field: the field keeps its value and Node's `TypeError` ends the program, uncaught (#2623). An
// object of the same type that isn't frozen is written through its view first.
const f = Object.freeze({ a: 1, b: 2 });
const plain = { a: 1, b: 2 };
const q = plain;
const k = "a";
q[k] = 7;
console.log(plain.a, f.a);
const r = f;
r[k] = 5;
console.log("not reached", f.a);
