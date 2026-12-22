// `"toString" in p` on a proxied record asks its `has` trap (#5441), as any other key does; without
// a trap, and on a plain record, the key every object inherits is there.
const log = [];
const p = new Proxy({ a: 1 }, {
  has(t, k) {
    log.push(String(k));
    return false;
  },
});
const dynamic = new Proxy({ a: 1 }, {
  has(t, k) {
    log.push(String(k));
    return k === "valueOf";
  },
});
const key = ["toString"][0];
console.log("toString" in p, "constructor" in p, key in p);
console.log("toString" in dynamic, "valueOf" in dynamic, key in dynamic);
console.log(log.join(", "));
const open = new Proxy({ a: 1 }, {});
const plain = { a: 1 };
console.log("toString" in open, "a" in open, "b" in open);
console.log("toString" in plain, "a" in plain, "b" in plain);
if (!("toString" in p)) {
  console.log("absent");
}
