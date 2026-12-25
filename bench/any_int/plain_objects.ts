// `plain_strings.ts` for elements that are objects, stored and pushed.
class K {
  n: number;
  constructor(n: number) {
    this.n = n;
  }
}
class H {
  s: K[] = [];
}
const h = new H();
const a: any = h;
const x: any[] = [new K(1)];
a.s = x;
const w = [new K(1), new K(2), new K(3)];
let n = 0;
for (let r = 0; r < 100; r++) {
  const y: K[] = [];
  for (let i = 0; i < 1000; i++) y.push(w[(i + r) % 3]);
  for (let k = 0; k < 3; k++) {
    for (let i = 0; i < y.length; i++) y[i] = w[(i + k) % 3];
  }
  n += y[7].n;
}
console.log(n, h.s[0].n);
