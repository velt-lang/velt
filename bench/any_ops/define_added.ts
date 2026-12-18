// `Object.defineProperty` of a key the type doesn't declare (#2554), in a hot loop, for
// instruction counts (bench/any_ops/define_added_rows.sh): each object gets an added property,
// which is then read through `any`, tested with `in`, and looked up as a missing key; the objects
// go at the end of each turn, and with them their entries.
class Point {
  x = 1;
}

let n = 0;
for (let i = 0; i < 20000; i++) {
  const p = new Point();
  Object.defineProperty(p as object, "tag", { value: i, configurable: true, writable: true });
  const a: any = p;
  n += a.tag as number;
  if ("tag" in a) {
    n++;
  }
  if (a.none === undefined) {
    n++;
  }
  n += a.x as number;
}
console.log(n);
