// The Node twin of tests/golden/lang/frozen_fresh_record_written.velt; its .out is what Node 22 prints.
const frozen = Object.freeze({ aborted: false, reason: "none" });
const seen = frozen;
const viewed = seen;
function fill(src) {
  let out = null;
  for (const k in src) {
    if (!out) out = {};
    out[k] = src[k];
  }
  return out;
}
function merged(a, b) {
  const out = { ...a };
  for (const k in b) {
    out[k] = b[k];
  }
  delete out["drop"];
  return out;
}
const tags = (names) => {
  let t = {};
  for (const n of names) {
    t[n] = true;
  }
  t = { ...t, count: names.length };
  return t;
};
function tagged(tag, p) {
  return { [tag]: p };
}
const key = "top";
const top = { [key]: 1 };
function bagOf(names) {
  const bag = Object.create(null);
  for (const n of names) {
    bag[n] = n.length;
  }
  bag.total = names.length;
  return bag;
}
console.log(JSON.stringify(fill({ a: 1, b: "x" })), JSON.stringify(fill({})));
console.log(JSON.stringify(merged({ a: 1, drop: 0 }, { b: 2 })), JSON.stringify(tags(["p", "q"])));
console.log(JSON.stringify(tagged("t", 1)), JSON.stringify(top));
console.log(JSON.stringify(bagOf(["ab", "c"])));
console.log(seen.aborted, viewed.reason, Object.isFrozen(frozen));
