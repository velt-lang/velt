// `new` of a class held as `any` with `number` parameters (no integer conversion).
class P { v: number; w: number; constructor(v: number, w: number) { this.v = v; this.w = w; } }
const K: any = P;
let sum = 0;
for (let k = 0; k < 100000; k++) { sum += new K(k, 2).v; }
console.log(sum);
