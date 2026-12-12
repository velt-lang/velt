// A write through `any` to a frozen object's field throws Node's `TypeError`, uncaught here: the
// object carries a frozen mark, which the write glue of `any` tests (#2623; before, #2554 refused
// it), here an `Object.freeze` result where a type whose fields can be written is expected.
const d = Object.freeze({ kind: "fn", anon: true });
const x = d;
x.anon = false;
console.log(d.anon);
