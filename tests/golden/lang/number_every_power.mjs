// The Node twin of number_every_power.velt.
const view = new DataView(new ArrayBuffer(8));
let a = 123456789;
let b = 362436069;
function next() {
  a = (a ^ (a << 13)) >>> 0;
  a = (a ^ (a >>> 17)) >>> 0;
  a = (a ^ (a << 5)) >>> 0;
  b = (Math.imul(b, 69069) + 1234567) >>> 0;
  return (a + b) >>> 0;
}

let sum = 0;
function add(text) {
  for (let i = 0; i < text.length; i++) {
    sum = (Math.imul(sum, 31) + text.charCodeAt(i)) >>> 0;
  }
}

let wrong = 0;
for (let e = 0; e < 2047; e++) {
  for (let k = 0; k < 60; k++) {
    const hi = ((e << 20) | (k === 0 ? 0 : next() & 0xfffff)) >>> 0;
    view.setUint32(0, hi);
    view.setUint32(4, k === 0 ? 0 : k === 1 ? 1 : next());
    const x = view.getFloat64(0);
    const text = String(x);
    add(text);
    if (Number(text) !== x) {
      wrong++;
    }
    add(String(Number(`${next() % 1000000}${next()}e${(next() % 700) - 360}`)));
  }
}
console.log(wrong, sum);
