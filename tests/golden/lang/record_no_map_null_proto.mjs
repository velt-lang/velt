// Twin of record_no_map_null_proto.velt.
const bare = Object.create(null);
console.log("bare", JSON.stringify(bare), Object.keys(bare).length, "a" in bare, "toString" in bare);
console.log(bare);
bare.x = 1;
console.log(bare, "x" in bare);
const lit = { a: 1 };
const inA = "a" in lit;
const inToString = "toString" in lit;
const inB = "b" in lit;
const json = JSON.stringify(lit);
console.log(lit, inA, inToString, inB, json);
