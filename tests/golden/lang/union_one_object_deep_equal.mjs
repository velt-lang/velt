// `deepEqual` of union values whose members may hold one object (#5379): by the objects' own
// classes, as `util.isDeepStrictEqual`, whichever members hold them.
import { isDeepStrictEqual as deepEqual } from "node:util";

class A {
  n = 1;
}

class B extends A {
  m = 2;
}

const b = new B();
const x = b;
const y = b;
const z = new B();
console.log(
  deepEqual(x, y),
  deepEqual(x, z),
  deepEqual(y, z),
  deepEqual([x], [y]),
  deepEqual({ k: x }, { k: z }),
  deepEqual(x, new A()),
);

class C {
  k = 1;
  call() {
    return "c";
  }
}

class D extends C {
  d = 4;
}

const c = new C();
const p1 = c;
const p2 = c;
const p3 = new C();
const p4 = new D();
const eq = (l, r) => deepEqual(l, r);
console.log(eq(p1, p2), eq(p1, p3), eq(p3, p1), eq(p1, p4), eq(new D(), p4));
const s1 = new Set ([b]);
const s2 = new Set ([b ]);
console.log(deepEqual(s1, s2));
const m1 = new Map ([[b, b]]);
const m2 = new Map ([[b, new B() ]]);
console.log(deepEqual(m1, m2));

