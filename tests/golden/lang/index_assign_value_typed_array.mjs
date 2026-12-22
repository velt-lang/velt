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

// An index that puts another object in the variable's place: the write goes into the old one, which
// JavaScript fixes first (#5503).
class Held {
  f = new Float64Array([1, 2, 3]);
  b = new Uint8Array([1, 2, 3]);
  o = { k: 1 };
  l = [1, 2, 3];
}

const held = new Held();
const old = { f: held.f, b: held.b, o: held.o, l: held.l };
const swap = (i) => {
  held.f = new Float64Array([7, 8, 9]);
  held.b = new Uint8Array([7, 8, 9]);
  held.o = { k: 7 };
  held.l = [7, 8, 9];
  return i;
};
const name = () => (swap(0) === 0 ? "k" : "");
console.log((held.f[swap(0)] = 2.5), held.f.join(), old.f.join());
held.b = old.b;
console.log((held.b[swap(1)] = 300), (held.b[swap(0)] += 1), held.b.join(), old.b.join());
held.o = old.o;
console.log((held.o[name()] = 5), held.o.k, old.o.k);
held.l = old.l;
console.log((held.l[swap(2)] = 6), held.l.join(), old.l.join());
