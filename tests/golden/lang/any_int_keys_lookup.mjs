// Node twin of any_int_keys_lookup.velt; a 64-bit integer past 2^53 is a BigInt here.
class Key {
  constructor(n) {
    this.n = n;
  }
}

class Other {
  n = "o";
}

class Named extends Map {
  label = "named";
}

const big = (v) => (typeof v === "bigint" && v !== 2n ? "number" : typeof v);

function show(name, c, keys) {
  for (const k of keys) {
    console.log(name, typeof k, String(k), c.has(k), c.get(k), c.delete(k), c.size);
  }
}

function showSet(name, c, keys) {
  for (const k of keys) {
    console.log(name, big(k), String(k), c.has(k), c.delete(k), c.size);
  }
}

const odd = [2.5, -2.5, NaN, Infinity, 4294967298, "2", "x" + "y", 2n, true, null, undefined];

show("i32", new Map([[2, "two"], [0, "zero"]]), odd);
show("i32", new Map([[2, "two"], [0, "zero"]]), [2, -0]);
show("named", new Named([[2, "two"]]), [2.5, "2", 2]);
show("nullable", new Map([[2, 20], [null, 30]]), [2.5, "2", null, 2]);
show("union", new Map([[2, 20], ["2", 22]]), [2.5, true, NaN, "2", 2]);
show("string", new Map([["2", 2]]), [2, 2.5, true, null, "3", "2"]);
show("bigint", new Map([[2n, "two"]]), [2, 2.5, "2", 2n]);
show("number", new Map([[2.5, 1], [NaN, 2], [0, 3]]), ["2.5", 2n, 2.5, NaN, -0]);

showSet("u8", new Set([44, 255, 0]), [300, -1, 256, 44.5, 44, 255, -0]);
showSet("i32", new Set([2]), odd);
showSet("bool", new Set([true]), [1, "true", true]);

const past = 9007199254740993n;
const top = 18446744073709551615n;
const minus = -1n;
showSet("i64", new Set([past, minus]), [9007199254740992, top, past, minus]);
showSet("u64", new Set([top]), [18446744073709551616, minus, top]);

const k = new Key(1);
const objects = new Map([[k, "k"]]);
console.log(objects.has(new Other()), objects.get(new Other()), objects.delete(5), objects.size);
console.log(objects.has(new Key(1)), objects.has(k), objects.get(k), objects.delete(k), objects.size);

const m = new Map([[2, "two"]]);
console.log(m.has(), m.get(), m.delete());
const nulls = new Set([null, 1]);
console.log(nulls.has(), nulls.delete(), nulls.has(undefined), nulls.has(null), nulls.size);
const gaps = new Map([[undefined, 7]]);
console.log(gaps.has(), gaps.get(), gaps.has(null), gaps.delete(), gaps.size);
console.log(m.has(2.5, "a" + m.size), m.get("z", [1], 3), m.delete(2.5, {}), m.has(2, "more"));

const w = new WeakMap();
w.set(k, "weak");
console.log(w.has(k), w.get(k), w.has(new Key(1)), w.delete(k), w.has(k));

const xs = [2, 0, 7];
const bs = [44, 0];
const ls = [past, 1];
for (const x of [2.5, 2, -0, NaN, "2", 2n, null, undefined]) {
  console.log(String(x), xs.includes(x), xs.indexOf(x), xs.lastIndexOf(x));
}
console.log(bs.includes(300), bs.indexOf(300), bs.includes(44), bs.lastIndexOf(-212));
console.log(ls.includes(9007199254740994), ls.includes(past), ls.indexOf(past), ls.indexOf(1.5));
