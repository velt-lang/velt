// An array of objects with integer members passed to a function called through `any`.
const f: any = (xs: { n: i32; s: string }[]): i32 => { let s: i32 = 0; for (const v of xs) s += v.n; return s; };
let sum = 0;
for (let r = 0; r < 20000; r++) sum += f([{ n: r, s: "a" }, { n: 1, s: "b" }, { n: 2, s: "c" }]);
console.log(sum);
