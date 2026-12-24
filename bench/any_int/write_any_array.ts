// An `any[]` of integers written through `any` to an `i32[]` field and read there.
class O { x: i32[] = []; }
const o = new O();
const a: any = o;
let sum = 0;
for (let r = 0; r < 20000; r++) {
  const xs: any[] = [];
  for (let k = 0; k < 16; k++) xs.push(k + r);
  a.x = xs;
  for (const v of o.x) sum += v;
}
console.log(sum);
