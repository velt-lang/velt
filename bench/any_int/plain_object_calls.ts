// `plain_objects.ts` in functions given the array.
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
function fill(y: K[], r: number) {
  for (let i = 0; i < y.length; i++) y[i] = w[(i + r) % 3];
}
function add(y: K[], n: number) {
  for (let i = 0; i < n; i++) y.push(w[i % 3]);
}
let n = 0;
for (let r = 0; r < 100; r++) {
  const y: K[] = [];
  add(y, 1000);
  for (let k = 0; k < 3; k++) fill(y, k);
  n += y[7].n;
}
fill(h.s, 1);
add(h.s, 2);
console.log(n, h.s[0].n, x.length);
