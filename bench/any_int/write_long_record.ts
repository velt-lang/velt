// A record of many keys written through any to a Record<string, i32> field often, one entry read
// each time (#5849).
class O {
  r: Record<string, i32> = {};
}
const o = new O();
const a: any = o;
const src: Record<string, number> = {};
for (let i = 0; i < 2000; i++) src["k" + i] = i;
let n = 0;
for (let i = 0; i < 20000; i++) {
  a.r = src;
  n += o.r["k7"];
}
console.log(n);
