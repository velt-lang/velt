// An array of integers passed to a function called through `any`.
const f: any = (xs: i32[]): i32 => { let s: i32 = 0; for (const v of xs) s += v; return s; };
let sum = 0;
for (let r = 0; r < 20000; r++) sum += f([r, 1, 2, 3, 4, 5, 6, 7]);
console.log(sum);
