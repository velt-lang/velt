// A long number[] written through any to an i32[] field often, one element read each time (#5849).
class O {
  x: i32[] = [];
}
const o = new O();
const a: any = o;
const xs: number[] = [];
for (let i = 0; i < 20000; i++) xs.push(i);
let n = 0;
for (let i = 0; i < 20000; i++) {
  a.x = xs;
  n += o.x[i & 7];
}
console.log(n);
