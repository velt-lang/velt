// The Node twin of tests/golden/std/deep_equal_large_any.velt.
import { isDeepStrictEqual as deepEqual } from "node:util";

function keys(n, prefix) {
  const out = [];
  for (let i = 0; i < n; i++) {
    out.push(prefix + i);
  }
  return out;
}

function record(ks) {
  const r = {};
  for (const k of ks) {
    r[k] = k.length;
  }
  return r;
}

function map(ks) {
  const m = new Map();
  for (const k of ks) {
    m.set(k, k.length);
  }
  return m;
}

function main() {
  const ks = keys(40, "k");
  const rev = ks.slice().reverse();
  const a = record(ks);
  const b = record(rev);
  console.log("records reversed", deepEqual(a, b), deepEqual(b, a));
  const fewer = record(rev.slice(1));
  const more = record(rev.concat(["extra"]));
  console.log("missing, extra", deepEqual(a, fewer), deepEqual(fewer, a), deepEqual(a, more));
  const changed = record(rev);
  changed["k7"] = 99;
  console.log("changed", deepEqual(a, changed));
  const m1 = map(ks);
  const m2 = map(rev.concat(["gone", "away"]));
  m2.delete("gone");
  m2.delete("away");
  console.log("maps with deleted entries", deepEqual(m1, m2), deepEqual(m2, m1));
  const wide = keys(35, "é").concat(keys(5, "z")).concat(keys(5, "Ω"));
  console.log("keys out of ASCII", deepEqual(record(wide), record(wide.slice().reverse())));
  const o1 = { a: 1, b: { c: [1, 2] } };
  const big1 = record(ks);
  const big2 = record(rev);
  console.log("nested", deepEqual({ big: big1, o: o1 }, { o: o1, big: big2 }));
  // Deleted entries (listed as `""`) stay out of the index, so a real key `""` is found.
  const dx = new Map();
  const dy = new Map();
  for (let i = 0; i < 3; i++) {
    dy.set("gone" + i, i);
  }
  dy.set("", 5);
  for (let i = 0; i < 40; i++) {
    dx.set("k" + i, i);
    dy.set("k" + (39 - i), 39 - i);
  }
  for (let i = 0; i < 3; i++) {
    dy.delete("gone" + i);
  }
  dx.set("", 5);
  console.log("deleted entries and a key ''", deepEqual(dx, dy), deepEqual(dy, dx));
}
main();
