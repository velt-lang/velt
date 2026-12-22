// `k in p` on a proxied record runs the `has` trap alone in a program that defines a record
// accessor (#5441), with a literal key and with one known only at run time; a plain record finds
// its accessors and entries.
const log = [];
const other = { z: 1 };
Object.defineProperty(other, "g", { get: () => 5, configurable: true });
const p = new Proxy({ a: 1 }, {
  has(t, k) {
    log.push("has " + String(k));
    return String(k) === "zz";
  },
  getOwnPropertyDescriptor(t, k) {
    log.push("descriptor " + String(k));
    return undefined;
  },
});
console.log("a" in p, "zz" in p, log.join(", "));
log.length = 0;
for (const k of ["a", "zz"]) {
  console.log(k in p);
}
for (const k of ["a", "zz", 1]) {
  console.log(k in p);
}
console.log(log.join(", "));
console.log("g" in other, "z" in other, "a" in other, "toString" in other);
