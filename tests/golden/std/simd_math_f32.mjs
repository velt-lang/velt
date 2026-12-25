// What simd_math_f32.velt prints, computed by Node: each lane is `Math.fround(Math.f(x))`.
// node tests/golden/std/simd_math_f32.mjs > tests/golden/std/simd_math_f32.out
const r = Math.fround;
const xs = [
  0.1, 0.5, 1, 2.5, 10, 88.7, 88.8, 1e-30, 12, 1000.5, 800000, 800001, 3e9, 3.4e38, 1e-45, 0,
].map(r);
for (const x of [...xs]) {
  xs.push(-x);
}
xs.push(NaN, Infinity, -Infinity, r(0.33333334));
for (const name of "exp expm1 log log2 log10 sin cos tan sinh cosh tanh".split(" ")) {
  console.log(name, xs.map((x) => String(r(Math[name](x)))).join(" "));
}
console.log(0);
