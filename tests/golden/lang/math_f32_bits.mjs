// What math_f32_bits.velt prints, computed by Node: `Math.fround` of each function's result.
// node tests/golden/lang/math_f32_bits.mjs > tests/golden/lang/math_f32_bits.out
const f = new Float32Array(1);
const u = new Uint32Array(f.buffer);
const fromBits = (b) => ((u[0] = b), f[0]);
const bits = (x) => (x === x ? ((f[0] = x), u[0]) : 0x7fc00000);
const mix = (h, x) => Math.imul(h ^ bits(x), 16777619) >>> 0;
const xs = [];
for (let i = 0; i < 4096; i++) xs.push(fromBits(i * 1048583), Math.fround((i - 2048) / 16));
const one = (name) => {
  let h = 2166136261;
  for (const x of xs) h = mix(h, Math.fround(Math[name](x)));
  console.log(name, h);
};
const two = (name, g) => {
  let h = 2166136261;
  for (let i = 0; i < xs.length; i++) h = mix(h, Math.fround(g(xs[i], xs[(i * 7 + 3) % xs.length])));
  console.log(name, h);
};
const names =
  "abs acos acosh asin asinh atan atanh cbrt ceil cos cosh exp expm1 floor fround log log10 log1p " +
  "log2 round sign sin sinh sqrt tan tanh trunc";
names.split(" ").forEach(one);
two("atan2", Math.atan2);
two("max", Math.max);
two("min", Math.min);
two("pow", Math.pow);
two("max3", (x, y) => Math.max(x, y, -x));
two("min5", (x, y) => Math.min(x, 1.5, y, -y, 100));

const show = (x) => (Object.is(x, -0) ? "-0" : `${Math.fround(x)}`);
const edges = [
  0, -0, 0.5, -0.5, 0.49999997, -0.49999997, 1.5, -1.5, 2.5, -2.5, 8388607.5, -8388607.5, 8388609,
  16777216, 3e38, -3e38, 1e-45, -1e-45, Infinity, -Infinity, NaN,
].map(Math.fround);
for (const x of edges) {
  const rounded = [Math.floor(x), Math.ceil(x), Math.trunc(x), Math.round(x)].map(show).join(" ");
  console.log(show(x), "|", rounded, "|", show(Math.sqrt(x)), show(Math.abs(x)), show(Math.sign(x)));
}
for (const x of edges) {
  const lows = [0, -0, 1, NaN].map((y) => show(Math.min(x, y)));
  const highs = [0, -0, 1, NaN].map((y) => show(Math.max(x, y)));
  console.log(show(x), "|", lows.join(" "), "|", highs.join(" "));
}
