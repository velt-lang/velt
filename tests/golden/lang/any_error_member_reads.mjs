const x = new Error("a");
console.log(x.message);
console.log(x.name, x.code);
const y = new RangeError("r");
console.log(y.message, y.name);
