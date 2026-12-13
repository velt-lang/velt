// A write through a view (`x` of an `any`) reaches the object the
// `any` holds, as a write through the `any` does: a frozen object's field is left as it was and
// Node's `TypeError` ends the program, uncaught here (#2623), never a frozen object changed.
const fz = Object.freeze({ f: 1 });
const rf = fz;
rf.f = 2;
console.log(fz.f, rf.f);
