// The Node twin of tests/golden/std/bigint_any.velt (the same program without its types).
const a = BigInt(255);
const b = BigInt(2);
const n = 3;
const s = "x";
console.log(a + b, a + s, s + a, typeof (a + b), `${a}`, String(a), "" + b);
console.log(a < b, a > n, a <= "300", b >= 2, a < 255.5, b > NaN);
console.log(a == BigInt(255), a === BigInt(255), a != b, a !== b, a == 255, b == 2, a == "255");
console.log(b == true, b == null, a == "0x10", a === 255);
const zero = BigInt(0);
console.log(a ? "yes" : "no", zero ? "yes" : "no", !zero, zero || "alt", a && "and");

const z = BigInt(0);
const o = BigInt(5);
const zs = z;
console.log(z ? "t" : "f", o ? "t" : "f", !z, z || "alt", o && "and", zs || "alt2");
console.log([z, o, BigInt(-1)].filter((v) => v).length);

const m = new Map();
m.set(BigInt(255), "v");
m.set(BigInt(255), "w");
console.log(m.get(BigInt(255)), m.has(BigInt(254)), m.size);
console.log(new Set([BigInt(1), BigInt(1), BigInt(2)]).size);
const ma = new Map();
ma.set(a, "w");
ma.set(255, "number");
console.log(ma.get(BigInt(255)), ma.get(255), ma.size);
const sa = new Set([a, BigInt(255), 255, "255"]);
console.log(sa.size);
console.log([BigInt(1), BigInt(2)].includes(BigInt(2)), [BigInt(1), BigInt(2)].indexOf(BigInt(2)));
const xs = [a, b];
console.log(xs.includes(BigInt(2)), xs.indexOf(BigInt(255)), xs.includes(2));
// A bigint beside an `any`: TypeScript types it `bigint`, and the `any` must hold one.
console.log(a - BigInt(2), BigInt(2) * a, a % BigInt(7), BigInt(1) << b, BigInt(2) ** b);
let x = BigInt(5);
x -= BigInt(1);
x **= BigInt(2);
console.log(x);
// A string beside a bigint is read as a bigint (StringToBigInt): exact at every size, and one
// that is no integer literal orders nothing and equals nothing.
const two = BigInt(2);
const neg = BigInt(-3);
const exact = BigInt("9007199254740993");
console.log(two < "2.5", two <= "2.5", two < "1e3", zero < "2.5", neg < "1e3", two < "3", "3" > two);
console.log(two == "2.0", two == "1e0", exact == "9007199254740993", exact == 9007199254740992);
console.log(a == " 0xff ", a == "0o377", a == "0b11111111", zero == "", zero == "  ", a == "-0x1", a == "+255", a == "000255");
console.log(3 < a, "300" > a, 300 >= a, "-4" < neg, BigInt(1) == true, zero == false, two == undefined);
// `==` with an object compares its `ToPrimitive`.
const arr = [2];
const num = { valueOf: () => 2 };
const big = { valueOf: () => BigInt(2) };
const text = { toString: () => "2" };
console.log(two == arr, two == num, two == big, two != text, two === arr);
// `Number` converts a bigint held as `any`.
console.log(Number(a), Number(neg), Number(exact), Number(a) + 1);
// Keys past 2^53 and past 2^1024 (where every number is `Infinity`) are told apart.
const keys = new Map();
const huge = BigInt(2) ** BigInt(1100);
const wide = BigInt(2) ** BigInt(62);
for (let i = 0; i < 300; i++) {
  keys.set(huge + BigInt(i), i);
  keys.set(wide + BigInt(i), -i);
  keys.set(-huge - BigInt(i), 1000 + i);
}
let total = 0;
for (let i = 0; i < 300; i++) {
  total += keys.get(huge + BigInt(i)) + keys.get(wide + BigInt(i)) + keys.get(-huge - BigInt(i));
}
console.log(keys.size, total, keys.has(huge + BigInt(300)));
// `Number` of a dynamic sum of bigints converts it too.
const five = BigInt(5);
console.log(Number(five + five), Number(five + BigInt(0)), Number(BigInt(0) + five));
// Strings with another number of digits, `"-0"`, and a sign before a radix prefix (no bigint).
const bigger = BigInt(2) ** BigInt(70);
console.log(two < "10", a > "99", bigger > "9007199254740993", a < "1000", neg > "-10");
console.log(zero == "-0", zero < "-0", BigInt(-255) == "-0xff", zero > "-0xff");
// Keys past 2^1024 that differ only above their lowest limb.
const middle = new Map();
for (let i = 0; i < 300; i++) {
  middle.set(huge + (BigInt(i) << BigInt(64)), i);
}
let found = 0;
for (let i = 0; i < 300; i++) {
  found += middle.get(huge + (BigInt(i) << BigInt(64)));
}
console.log(middle.size, found);
// Keys that differ only in the high bits of a limb.
const tops = new Set();
for (let i = 0; i < 300; i++) {
  tops.add(BigInt(i) << BigInt(56));
  tops.add(huge + (BigInt(i) << BigInt(120)));
}
console.log(tops.size, tops.has(BigInt(299) << BigInt(56)), tops.has(huge + (BigInt(300) << BigInt(120))));
// `Number` of an object whose `ToPrimitive` is a bigint converts that.
const held = { valueOf: () => BigInt(7) };
console.log(Number(held), Number(held) + 1);
