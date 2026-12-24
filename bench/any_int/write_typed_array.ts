// Control: an `i32[]` written through `any` to an `i32[]` field is that array.
class O { x: i32[] = []; }
const o = new O();
const a: any = o;
let sum = 0;
for (let r = 0; r < 20000; r++) {
  const xs: i32[] = [1, 2, 3, 4, 5, 6, 7, 8];
  a.x = xs;
  for (const v of o.x) sum += v;
}
console.log(sum);
