// The buffered channel keeps the object and never calls its callback.
function use(z) {
  z.cb(1);
}
function main() {
  let n = 0;
  use({ cb: (x) => { n += x; }, z: 1 });
  const c = [];
  c.push({ cb: (s) => { console.log(s); }, a: "x" });
  console.log(n);
}
main();
