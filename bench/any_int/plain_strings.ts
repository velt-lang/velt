// Strings stored into a plain `string[]` in a program that has a view of that type too (#5849): the
// view's part of a store must cost the plain array nothing.
class H {
  s: string[] = [];
}
const h = new H();
const a: any = h;
const x: any[] = ["a"];
a.s = x;
const w = ["p", "q", "r"];
const y: string[] = [];
for (let i = 0; i < 1000; i++) y.push("e");
for (let r = 0; r < 300; r++) {
  for (let i = 0; i < y.length; i++) y[i] = w[(i + r) % 3];
}
console.log(y[5], y.length, h.s[0]);
