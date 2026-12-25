// `push` of numbers onto a `number[]` held as `any` (no integer conversion).
let sum = 0;
for (let r = 0; r < 200; r++) {
  const xs: number[] = [];
  const a: any = xs;
  for (let k = 0; k < 1000; k++) { a.push(k); }
  sum += xs[999] + xs.length;
}
console.log(sum);
