const parse = Number.parseFloat;
const isInt = Number.isInteger;
const finite = Number.isFinite;
const nan = Number.isNaN;
const safe = Number.isSafeInteger;
const forKey = Symbol.for;
const keyFor = Symbol.keyFor;

console.log(parse("1.5"), isInt(3), isInt(2.5), finite(1 / 0), nan(NaN), safe(2 ** 60));
console.log(forKey("a") === Symbol.for("a"), keyFor(Symbol.for("q")));
console.log([1, 2.5, 4].filter(Number.isInteger), ["1.5", "2"].map((s) => parse(s)));
console.log(Number.parseFloat === parseFloat, Number.parseInt === parseInt, parse === parseFloat);
console.log(Number.isNaN === isNaN, Number.isFinite === isFinite, Number.parseFloat === Number.parseInt);
console.log(typeof Symbol.for, typeof Number.parseFloat, typeof Number.MAX_SAFE_INTEGER, typeof Symbol.iterator);
