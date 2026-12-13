// A write through a view (a program with typed proxies converting an `any` to another object
// type) to a frozen object's field: the write goes through `any` to the object, whose frozen mark
// keeps the field and Node's `TypeError` ends the program, uncaught (#2623). An object of the
// same type that isn't frozen is written through its view first.
const fz = Object.freeze({ name: "a", n: 1 });
const plain = { name: "a", n: 1 };
const held = fz;
const other = plain;
const p = new Proxy({ name: "x", extra: 1 }, {});
const w = other;
w.name = "b";
console.log(p.name, plain.name);
const v = held;
v.name = "c";
console.log("unreached", fz.name);
