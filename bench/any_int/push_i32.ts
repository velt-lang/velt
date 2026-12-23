// `push` of integers onto an `i32[]` held as `any`.
let sum = 0;
for (let r = 0; r < 200; r++) {
  const xs: i32[] = [];
  const a: any = xs;
  for (let k = 0; k < 1000; k++) { a.push(k); }
  sum += xs[999] + xs.length;
}
console.log(sum);
