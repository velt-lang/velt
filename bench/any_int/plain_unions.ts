// `plain_strings.ts` for elements that are a string or a number, stored and pushed.
type E = string | number;
class H {
  s: E[] = [];
}
const h = new H();
const a: any = h;
const x: any[] = ["a"];
a.s = x;
const w: E[] = ["p", 2, "r"];
let n = 0;
for (let r = 0; r < 100; r++) {
  const y: E[] = [];
  for (let i = 0; i < 1000; i++) y.push(w[(i + r) % 3]);
  for (let k = 0; k < 3; k++) {
    for (let i = 0; i < y.length; i++) y[i] = w[(i + k) % 3];
  }
  n += y.length;
}
console.log(n, h.s[0]);
