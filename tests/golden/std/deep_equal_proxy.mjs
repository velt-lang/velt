import { isDeepStrictEqual as deepEqual } from "node:util";
class Box { constructor(v) { this.v = v; } }
class G { constructor() { this.box = new Box(1); } }
class Other { constructor() { this.box = new Box(1); } }
function main() {
  const g = new G();
  const p = new Proxy(g, {});
  console.log("plain", deepEqual(p, g), deepEqual(g, p), deepEqual(p, new G()), deepEqual(p, p));
  console.log("other class", deepEqual(p, new Other()));
  const pp = new Proxy(p, {});
  console.log("proxy of proxy", deepEqual(pp, g), deepEqual(pp, p));
  const o = { a: 1, b: [2, 3] };
  const po = new Proxy(o, {});
  console.log("object", deepEqual(po, { a: 1, b: [2, 3] }), deepEqual(po, { a: 1, b: [2, 4] }), deepEqual(po, { a: 1 }));
  const doubled = new Proxy(o, { get(t, k) { return k === "a" ? 2 : t[k]; } });
  console.log("get trap", deepEqual(doubled, { a: 2, b: [2, 3] }), deepEqual(doubled, o));
  const hidden = new Proxy(o, { ownKeys(t) { return ["a"]; } });
  console.log("ownKeys trap", deepEqual(hidden, { a: 1 }), deepEqual(hidden, o));
  const xs = [1, 2, 3];
  const px = new Proxy(xs, {});
  console.log("array", deepEqual(px, [1, 2, 3]), deepEqual(px, [1, 2]), deepEqual(px, { 0: 1, 1: 2, 2: 3 }));
  const nested = { inner: new Proxy({ n: 5 }, {}) };
  console.log("nested", deepEqual(nested, { inner: { n: 5 } }), deepEqual(nested, { inner: { n: 6 } }));
  const c = { a: 1, self: null };
  const pc = new Proxy(c, {});
  c.self = pc;
  const d = { a: 1, self: null };
  d.self = d;
  console.log("cycle", deepEqual(pc, c), deepEqual(pc, d), deepEqual(pc, { a: 1, self: { a: 2, self: null } }));
}
main();
