// Records of integers written through `any` to a `Record<string, i32>` field and read there.
class O { r: Record<string, i32> = {}; }
const o = new O();
const a: any = o;
let sum = 0;
for (let r = 0; r < 20000; r++) {
  a.r = { a: r, b: 1, c: 2 };
  sum += o.r["a"] + o.r["b"] + o.r["c"];
}
console.log(sum);
