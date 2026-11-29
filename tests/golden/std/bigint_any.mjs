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
