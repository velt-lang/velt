// `plain_strings.ts` with a `push` for each store.
class H {
  s: string[] = [];
}
const h = new H();
const a: any = h;
const x: any[] = ["a"];
a.s = x;
const w = ["p", "q", "r"];
let n = 0;
for (let r = 0; r < 300; r++) {
  const y: string[] = [];
  for (let i = 0; i < 1000; i++) y.push(w[(i + r) % 3]);
  n += y.length;
}
console.log(n, h.s[0]);
