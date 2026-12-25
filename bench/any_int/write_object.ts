// Objects with integer members written through `any` to a field of an object type and read there.
class O { p: { a: i32; b: i32; c: i32 } = { a: 0, b: 0, c: 0 }; }
const o = new O();
const a: any = o;
let sum = 0;
for (let r = 0; r < 20000; r++) {
  a.p = { a: r, b: 1, c: 2 };
  sum += o.p.a + o.p.b + o.p.c;
}
console.log(sum);
