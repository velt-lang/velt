// What math_f32_bitwise.velt prints, computed by Node: an `f32` is `Math.fround` of its value.
// node tests/golden/lang/math_f32_bitwise.mjs > tests/golden/lang/math_f32_bitwise.out
const fr = Math.fround;

function each(x, i, n) {
  console.log(x | 0, ~~x, ~x, x >>> 0, x >> 1, x << 2, x & 255, x ^ 3, 7 & x, 1 << (x & 7));
  console.log(Math.floor(x) | 0, Math.round(x) & 255, ~~Math.abs(x), Math.floor(x) >> 1, Math.trunc(x) >>> 24);
  console.log(Math.max(0, Math.min(255, x)) | 0, fr(x * 255) | 0, fr(x + x) | 0, x | x, x | i, i & x, x | n, n ^ x);
  console.log(x | 16777217, x & (16777216 + 1), 33554433 ^ x, x & 0xffffffff, fr(fr(Math.sqrt(x)) * 16777216) & 16777215);
}

function assigned(f) {
  const xs = new Float32Array([f, 2.5]);
  xs[0] ^= 5;
  xs[1] >>= 1;
  console.log(fr(Math.floor(f) | 0), fr(Math.abs(f) & 6), fr(f << 3), fr(f >>> 0), fr(16777217), [...xs], 1, 0 | f);
}

for (const x of [7.6, -7.6, 0, -0, 0.99, 2147483648, -2147483904, 4294967296, 3e9, 1e20, -1e38, NaN, Infinity, -Infinity]) {
  each(fr(x), 9, 21.7);
}
for (const x of [7.6, -7.6, 300.5, 3e9, NaN]) assigned(fr(x));
const pixel = [0.2, 0.5, 1.7].map(fr);
const [r, g, b] = pixel.map((v) => Math.min(255, Math.round(fr(v * 255))) | 0);
console.log(((r << 16) | (g << 8) | b).toString(16), pixel[pixel[2] | 0]);
