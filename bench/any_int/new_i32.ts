// `new` of a class held as `any` with `i32` parameters.
class P { v: i32; w: i32; constructor(v: i32, w: i32) { this.v = v; this.w = w; } }
const K: any = P;
let sum = 0;
for (let k = 0; k < 100000; k++) { sum += new K(k, 2).v; }
console.log(sum);
