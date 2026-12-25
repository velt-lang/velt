// Rows pushed through `any` onto a `number[][]` and read through its type: each is an array of the
// element's own type, so the reads cost what they cost in a program without `any`.
const g: number[][] = [];
const a: any = g;
for (let i = 0; i < 2000; i++) {
  const r: number[] = [i, i + 1, i + 2];
  a.push(r);
}
function sum(m: number[][]): number {
  let s = 0;
  for (let i = 0; i < m.length; i++) {
    for (let j = 0; j < 3; j++) { s += m[i][j]; }
  }
  return s;
}
let t = 0;
for (let k = 0; k < 300; k++) { t += sum(g); }
console.log(t);
