// Stores into plain arrays of a type that has views in the program, and into a view.
class O { x: i32[] = [0]; }
const o = new O();
const a: any = o;
function fill(v: i32[], n: i32, k: i32): i32 {
  for (let i: i32 = 0; i < n; i++) {
    v[i] = i ^ k;
  }
  return v[n - 1];
}
const xs: i32[] = [];
for (let i: i32 = 0; i < 1000; i++) {
  xs.push(i);
}
let sum = 0;
for (let r: i32 = 0; r < 20000; r++) {
  sum += fill(xs, 1000, r);
  xs[r % 1000] = r;
  sum += xs[(r * 7) % 1000];
}
const from: any[] = [];
for (let i = 0; i < 1000; i++) {
  from.push(i);
}
a.x = from;
for (let r: i32 = 0; r < 200; r++) {
  sum += fill(o.x, 1000, r);
}
console.log(sum);
