// `new` of a class held as `any` whose integer rest parameter a spread fills.
class S { vs: i32[]; constructor(...vs: i32[]) { this.vs = vs; } }
const N: any = S;
let sum = 0;
const args: any[] = [1, 2, 3, 4];
for (let k = 0; k < 20000; k++) { sum += new N(...args).vs.length; }
console.log(sum);
