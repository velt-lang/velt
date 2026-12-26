// Twin of record_no_map_null_proto.velt.
const bare = Object.create(null);
console.log("bare", JSON.stringify(bare), Object.keys(bare).length, "a" in bare, "toString" in bare);
console.log(bare);
bare.x = 1;
console.log(bare, "x" in bare);
const lit = { a: 1 };
console.log(lit, "a" in lit, "toString" in lit, "b" in lit, JSON.stringify(lit));
