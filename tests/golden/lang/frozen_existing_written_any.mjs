// A write through `any` to a frozen object's field throws Node's `TypeError`, uncaught here: the
// object carries a frozen mark, which the write glue of `any` tests (#2623; before, #2554 refused
// it), here a value frozen where it is.
const config = { name: "app", port: 80 };
Object.freeze(config);
const x = config;
x.port = 81;
console.log(config.port);
