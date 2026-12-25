// `unshift` and `splice` of integers on an `i32[]` held as `any`.
let sum = 0;
for (let r = 0; r < 2000; r++) {
  const xs: i32[] = [1, 2, 3];
  const a: any = xs;
  for (let k = 0; k < 20; k++) { a.unshift(k, k); a.splice(1, 2, k, k); }
  sum += xs[0] + xs.length;
}
console.log(sum);
