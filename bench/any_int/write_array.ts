// Arrays of integers written through `any` to an `i32[]` field and read there.
class O { x: i32[] = []; }
const o = new O();
const a: any = o;
let sum = 0;
for (let r = 0; r < 20000; r++) {
  a.x = [r, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
  for (const v of o.x) sum += v;
}
console.log(sum);
