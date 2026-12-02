const two63 = 9223372036854775808;
const keys = [
  -two63, two63, -two63 * 2, two63 * 2, 1e300, -1e300, Infinity, -Infinity, NaN, 0, -0,
  9007199254740993, -9007199254740992, 4611686018427387904, 0.5, -0.5, 1e18 + 0.5,
];

const m = new Map();
for (let i = 0; i < keys.length; i++) {
  m.set(keys[i], i);
}
console.log(m.size);
let found = "";
for (const k of keys) {
  found += `${m.get(k)} `;
}
console.log(found);
console.log(m.get(two63 - 1024), m.has(-two63 + 2048), m.get(Math.sqrt(-1)));

m.delete(-two63);
console.log(m.has(NaN), m.has(-two63), m.size);
m.set(-two63, 100);
m.delete(NaN);
console.log(m.has(NaN), m.get(-two63), m.size);

const c = new Map();
c.set(9223372036854775808, "2^63");
c.set(-9223372036854775808, "-2^63");
c.set(1e300, "1e300");
c.set(NaN, "nan");
c.set(4.5, "4.5");
let byText = "";
for (const t of ["9223372036854775808", "-9223372036854775808", "1e300", "NaN", "4.5"]) {
  byText += `${c.get(parseFloat(t))} `;
}
console.log(byText);
console.log(c.get(-(0 / 0)), c.has(-NaN), c.get(0 * Infinity));

const f = new Map();
const fkeys = [
  -two63, two63, 1e30, -1e30, Infinity, NaN, 16777217, 0.25,
].map(Math.fround);
for (let i = 0; i < fkeys.length; i++) {
  f.set(fkeys[i], i);
}
let ffound = "";
for (const k of fkeys) {
  ffound += `${f.get(k)} `;
}
console.log(f.size, ffound);

const s = new Set(keys);
console.log(s.size, s.has(two63 * 4), s.has(-Infinity), s.has(NaN));
