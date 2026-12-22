// Node twin of nan_bytes.velt.
function f64Bytes(x) {
  const f = new Float64Array(1);
  f[0] = x;
  return Array.from(new Uint8Array(f.buffer)).join(",");
}

function f32Bytes(x) {
  const f = new Float32Array(1);
  f[0] = x;
  return Array.from(new Uint8Array(f.buffer)).join(",");
}

function viewBytes(x) {
  const v = new DataView(new ArrayBuffer(12));
  v.setFloat64(0, x, true);
  v.setFloat32(8, x, false);
  return Array.from(new Uint8Array(v.buffer)).join(",");
}

const text = "x";
const sources = [
  ["NaN", NaN],
  ["Number.NaN", Number.NaN],
  ['Number("x")', Number(text)],
  ['parseFloat("x")', parseFloat(text)],
  ['parseInt("x")', parseInt(text)],
  ["invalid Date", new Date(text).getTime()],
  ["Date out of range", new Date(8.64e15 + 1).getTime()],
  ["Math.hypot of five", Math.hypot(1, 2, 3, 4, NaN)],
  ["3 * NaN", 3 * NaN],
];
for (const [name, x] of sources) {
  console.log(name, f64Bytes(x), "|", f32Bytes(x), "|", viewBytes(x));
}

const zero = sources.length - sources.length;
const made = f64Bytes(zero / zero);
console.log("Math.sqrt(-1) as 0 / 0:", f64Bytes(Math.sqrt(zero - 1)) === made);
