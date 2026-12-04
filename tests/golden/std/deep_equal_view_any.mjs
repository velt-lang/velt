import { isDeepStrictEqual as deepEqual } from "node:util";
// The Node twin of tests/golden/std/deep_equal_view_any.velt, its types left out.

class Bag extends Set {
  s = 1;
}
class Gen extends Map {
  f = 1;
}
class Tagged extends DataView {
  tag = "t";
  constructor(b) {
    super(b);
  }
}
class Held extends WeakMap {
  w = "w";
}
function main() {
  const b1 = new ArrayBuffer(2);
  const b2 = new ArrayBuffer(2);
  new DataView(b2).setUint8(0, 1);
  const d1 = new DataView(b1);
  const d2 = new DataView(b2);
  const a1 = b1;
  const a2 = b2;
  const w1 = new WeakMap();
  const w2 = new WeakMap();
  const s1 = new WeakSet();
  const s2 = new WeakSet();
  const t1 = new Tagged(b1);
  const t2 = new Tagged(b2);
  const g1 = new Gen();
  const g2 = new Gen();
  g2.set("a", 1);
  const q1 = new Bag();
  const q2 = new Bag();
  q2.add(3);
  const ga = g1;
  const gb = g2;
  const qa = q1;
  const qb = q2;
  const h1 = new Held();
  const h2 = new Held();
  console.log(deepEqual(d1, d2), deepEqual(a1, a2), deepEqual(w1, w2), deepEqual(s1, s2));
  console.log(deepEqual(t1, t2), deepEqual(qa, qb), deepEqual(ga, gb), deepEqual(h1, h2));
  console.log(deepEqual(d1, d1), deepEqual(t1, t1), deepEqual(qa, qa), deepEqual(h1, h1));
  console.log(deepEqual([t1], [t2]), deepEqual({ v: d1 }, { v: d2 }), deepEqual([t1], [t1]));
  // One level down inside an `any`: an array and an object holding the views.
  const arr1 = [new DataView(b1)];
  const arr2 = [new DataView(b2)];
  const obj1 = { v: new DataView(b1), q: q1 };
  const obj2 = { v: new DataView(b2), q: q1 };
  const obj3 = { v: new DataView(b1), q: q2 };
  console.log(deepEqual(arr1, arr2), deepEqual(obj1, obj2), deepEqual(obj1, obj3), deepEqual(arr1, arr1));
}
main();
