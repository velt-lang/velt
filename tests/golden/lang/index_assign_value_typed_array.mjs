// The value of an assignment to a typed array's element is the number assigned, not the element it
// is stored as; `||=`, `&&=` and `??=` give the element where they don't write (#5488).
const f64 = new Float64Array(3);
const f32 = new Float32Array(1);
const u8 = new Uint8Array(2);
let i = 0;
let calls = 0;
const next = () => ++calls;
console.log((f64[i++] ||= 1.5), (f64[i++] &&= 2), (f64[i++] ??= 3), i, f64[0], f64[1], f64[2]);
console.log((f64[0] ||= next()), (f64[0] &&= 4), calls, f64[0], (f64[1] ||= f64[2] ||= 7), f64[1]);
console.log((f32[0] ||= 0.1), f32[0] === 0.1, (u8[--i - 1] = 300), (u8[0] += 257), i, u8[1], u8[0]);
