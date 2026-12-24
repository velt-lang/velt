// What math_f32_elsewhere.velt prints, computed by Node: an `f32` is `Math.fround` of its value,
// and the values that meet a number are numbers.
// node tests/golden/lang/math_f32_elsewhere.mjs > tests/golden/lang/math_f32_elsewhere.out
const r = Math.fround;
const { sqrt, cbrt } = Math;

console.log([r(sqrt(2)), r(sqrt(3))], new Set([r(sqrt(2))]), { a: r(cbrt(2)), f: r(sqrt(2)) }, r(sqrt(2)));
console.log(r(sqrt(2)), [sqrt(2), sqrt(3), 0.5], [r(cbrt(2)), r(cbrt(3))]);
console.log(new Set([r(sqrt(2))]));
console.log(new Set([sqrt(2), 0.5]));
const o = { f: 0.5, set(v) {} };
console.log(o, { f: r(sqrt(2)) });
console.log(r(sqrt(2)));
console.log({ a: sqrt(2) });
console.log([sqrt(2), sqrt(3), 1], [sqrt(2), sqrt(3), 1]);
console.log([sqrt(2), sqrt(3), 1]);
console.log([sqrt(2), sqrt(3), 1]);
console.log([sqrt(2), sqrt(3), 0.5]);
console.log([sqrt(2), sqrt(3), 0.5]);
