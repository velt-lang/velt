// `plain_strings.ts` in functions given the array.
class H {
  s: string[] = [];
}
const h = new H();
const a: any = h;
const x: any[] = ["a"];
a.s = x;
const w = ["p", "q", "r"];
function fill(y: string[], r: number) {
  for (let i = 0; i < y.length; i++) y[i] = w[(i + r) % 3];
}
function add(y: string[], n: number) {
  for (let i = 0; i < n; i++) y.push(w[i % 3]);
}
const y: string[] = [];
add(y, 1000);
for (let r = 0; r < 300; r++) fill(y, r);
fill(h.s, 1);
add(h.s, 2);
console.log(y[5], y.length, h.s.join(), x.length);
