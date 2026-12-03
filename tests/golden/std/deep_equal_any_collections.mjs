// The Node twin of tests/golden/std/deep_equal_any_collections.velt.
import { isDeepStrictEqual as deepEqual } from "node:util";
const s1 = new Set([1, 2]);
const s2 = new Set([2, 1]);
const m1 = new Map([[{ k: 1 }, 1]]);
const m2 = new Map([[{ k: 1 }, 1]]);
const n1 = new Map([[1, "a"]]);
const n2 = new Map([[1, "a"]]);
const o1 = { s: new Set([1]) };
const o2 = { s: new Set([1]) };
const t1 = new Map([["a", 1], ["b", 2]]);
const t2 = new Map([["b", 2], ["a", 1]]);
console.log("set", deepEqual(s1, s2), deepEqual(s1, s1));
console.log("map with object keys", deepEqual(m1, m2));
console.log("map with number keys", deepEqual(n1, n2));
console.log("set in an object", deepEqual(o1, o2));
console.log("map with string keys", deepEqual(t1, t2));

// Members that differ, or sizes.
const s3 = new Set([1, 3]);
const s4 = new Set([1, 2, 3]);
console.log("set differs", deepEqual(s1, s3), deepEqual(s1, s4), deepEqual(s4, s1));
const n3 = new Map([[1, "b"]]);
const n4 = new Map([[2, "a"]]);
console.log("map differs", deepEqual(n1, n3), deepEqual(n1, n4));

// Objects as members, out of order; each of `a`'s matches another of `b`'s.
const os1 = new Set([{ a: 1 }, { a: 2 }, [3]]);
const os2 = new Set([[3], { a: 2 }, { a: 1 }]);
const os3 = new Set([{ a: 1 }, { a: 1 }, [3]]);
console.log("set of objects", deepEqual(os1, os2), deepEqual(os1, os3), deepEqual(os3, os1));
const om1 = new Map([[{ k: 1 }, "x"], [{ k: 2 }, "y"]]);
const om2 = new Map([[{ k: 2 }, "y"], [{ k: 1 }, "x"]]);
const om3 = new Map([[{ k: 2 }, "x"], [{ k: 1 }, "y"]]);
console.log("map of object keys", deepEqual(om1, om2), deepEqual(om1, om3));

// Deleted members are left out.
const d1 = new Set([5, 6, 7]);
d1.delete(6);
const d2 = new Map([[1, "a"], [2, "b"], [3, "c"]]);
d2.delete(1);
d2.delete(3);
d2.set(4, "d");
console.log(
  "after delete",
  deepEqual(d1, new Set([7, 5])),
  deepEqual(d2, new Map([[4, "d"], [2, "b"]])),
  deepEqual(d1, new Set([5, 6, 7])),
);

// Empty ones; a `Set` and a `Map` differ; number keys and string keys differ.
const e1 = new Set();
const e2 = new Set();
const e3 = new Map();
const e4 = new Map();
console.log("empty", deepEqual(e1, e2), deepEqual(e3, e4), deepEqual(e1, e3));
const k1 = new Map([[1, 1]]);
const k2 = new Map([["1", 1]]);
console.log("key types", deepEqual(k1, k2), deepEqual(k2, k1));

// `NaN` and nested collections.
const nan1 = new Set([NaN, 1]);
const nan2 = new Set([1, NaN]);
console.log("NaN", deepEqual(nan1, nan2));
const nest1 = [new Map([[1, new Set(["a", "b"])]]), new Set([new Map([[2, 3]])])];
const nest2 = [new Map([[1, new Set(["b", "a"])]]), new Set([new Map([[2, 3]])])];
const nest3 = [new Map([[1, new Set(["b", "c"])]]), new Set([new Map([[2, 3]])])];
console.log("nested", deepEqual(nest1, nest2), deepEqual(nest1, nest3));

// A `Map` with string keys and one with other keys holding the same entries are equal.
const sk = new Map([["a", 1]]);
const ak = new Map([["a", 1]]);
const ak2 = new Map([["a", 2]]);
const nk = new Map([[1, 1]]);
console.log("key types mixed", deepEqual(sk, ak), deepEqual(ak, sk), deepEqual(sk, ak2), deepEqual(new Map([["1", 1]]), nk));

// Subclasses compare by their members; a subclass and its base class differ.
class S extends Set {}
class M extends Map {}
const ss1 = new S();
ss1.add(1);
ss1.add(2);
const ss2 = new S();
ss2.add(2);
ss2.add(1);
const ms1 = new M();
ms1.set(1, "a");
const ms2 = new M();
ms2.set(1, "b");
console.log("subclasses", deepEqual(new S(), new S()), deepEqual(ss1, ss2), deepEqual(ss1, new Set([1, 2])), deepEqual(ms1, ms2));

// Primitive members of every kind, out of order, and a large set with a deleted entry.
const p1 = new Set([0, NaN, "1", 1, null, undefined, true, { a: 1 }]);
const p2 = new Set([{ a: 1 }, true, undefined, null, 1, "1", NaN, -0]);
const big1 = new Set([-1]);
const big2 = new Set();
for (let i = 0; i < 2000; i++) {
  big1.add(i);
  big2.add(1999 - i);
}
big1.delete(-1);
console.log("primitives", deepEqual(p1, p2), "large", deepEqual(big1, big2));

// Booleans and `null` / `undefined` are members of their own.
const bt = new Set([true]);
const bf = new Set([false]);
const btf = new Set([true, false]);
const nl = new Set([null]);
const ud = new Set([undefined]);
console.log("booleans", deepEqual(bt, bf), deepEqual(btf, new Set([false, true])), deepEqual(nl, ud));

// A string-keyed map's key `""` holding `undefined` is a member (not a deleted entry).
const eu1 = new Map([["", undefined]]);
const eu2 = new Map([["", undefined]]);
const gone = new Map([["x", 1]]);
gone.delete("x");
console.log("key '' holding undefined", deepEqual(eu1, eu2), deepEqual(eu2, eu1), deepEqual(gone, eu2));

// A subclass with fields of its own stays an ordinary class: by identity, as before.
class F extends Set {
  constructor(tag) {
    super();
    this.tag = tag;
  }
}
const f1 = new F(1);
f1.add(1);
const f2 = new F(2);
f2.add(1);
console.log("subclass with fields", deepEqual(f1, f2), deepEqual([f1], [f2]), deepEqual(f1, f1));

// A generic subclass compares by its members.
class G extends Set {}
const g1 = new G();
g1.add(1);
g1.add(2);
const g2 = new G();
g2.add(2);
g2.add(1);
console.log("generic subclass", deepEqual(g1, g2), deepEqual(new G(), new G()));

// A string-keyed map's deleted entries (listed as `""` holding `undefined`) next to live ones,
// against keyed maps: the map's live count tells which are members.
const da = new Map([["", 1], ["x", undefined]]);
da.delete("");
const db = new Map([["y", 1], ["x", 2]]);
db.delete("y");
const two = new Map([["x", 1], ["", undefined]]);
two.delete("x");
const four = new Map([["a", undefined], ["", undefined]]);
four.delete("a");
console.log(
  "deleted next to live",
  deepEqual(da, new Map([["x", undefined]])),
  deepEqual(db, new Map([["x", 2], ["", undefined]])),
  deepEqual(two, new Map([["", undefined]])),
  deepEqual(new Map([["", undefined]]), four),
);
