// The Node twin of tests/golden/std/deep_equal_node.velt (the same program without its types).
import { isDeepStrictEqual as deepEqual } from "node:util";
class P {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
}
class Q extends P {
  z = 1;
}
class Sq {
  constructor(s) {
    this.s = s;
  }
  area() {
    return this.s * this.s;
  }
}
class Ring {
  next = null;
  constructor(v) {
    this.v = v;
  }
}
class Pt {
  tag = "t";
  #secret;
  constructor(x, s) {
    this.x = x;
    this.#secret = s;
  }
  get double() {
    return this.x * 2;
  }
}
function line(name, r) {
  console.log(name, r.map((b) => (b ? "T" : "F")).join(""));
}

line("classes", [
  deepEqual(new P(1, "a"), new P(1, "a")),
  deepEqual(new P(1, "a"), new P(2, "a")),
  deepEqual(new P(1, "a"), new Q(1, "a")),
  deepEqual(new Q(1, "a"), new Q(1, "a")),
  deepEqual(new Pt(1, 5), new Pt(1, 6)),
  deepEqual(new Pt(1, 5), new Pt(2, 5)),
  deepEqual([new P(1, "a")], [new P(1, "a")]),
  deepEqual(new Map([[1, new P(1, "a")]]), new Map([[1, new P(1, "a")]])),
  deepEqual(new Set([new P(1, "a")]), new Set([new P(1, "a")])),
  deepEqual(new Map([[new P(1, "a"), 1]]), new Map([[new P(1, "a"), 1]])),
]);

const r1 = new Ring(1);
r1.next = r1;
const r2 = new Ring(1);
r2.next = r2;
const r3 = new Ring(1);
const r4 = new Ring(1);
r3.next = r4;
r4.next = r3;
const r5 = new Ring(2);
r5.next = r5;
line("cycles", [deepEqual(r1, r2), deepEqual(r1, r3), deepEqual(r1, r5)]);

line("numbers", [
  deepEqual(0, -0),
  deepEqual(NaN, NaN),
  deepEqual([0], [-0]),
  deepEqual({ a: -0 }, { a: 0 }),
  deepEqual(0, -0),
  deepEqual([NaN], [NaN]),
]);

line("sets", [
  deepEqual(new Set([1, 2, 3]), new Set([3, 2, 1])),
  deepEqual(new Set([1, 2]), new Set([1, 3])),
  deepEqual(new Set([[1], [2]]), new Set([[2], [1]])),
]);

line("dates", [
  deepEqual(new Date(5), new Date(5)),
  deepEqual(new Date(5), new Date(6)),
  deepEqual({ d: new Date(NaN) }, { d: new Date(NaN) }),
]);

line("typed", [
  deepEqual(new Uint8Array([1, 2]), new Uint8Array([1, 2])),
  deepEqual(new Uint8Array([1, 2]), new Uint8Array([1, 3])),
  deepEqual(new Uint8Array([1, 2]), new Uint8Array([1, 2, 0])),
  deepEqual(new Float64Array([NaN, 0]), new Float64Array([NaN, 0])),
  deepEqual(new Float64Array([0]), new Float64Array([-0])),
  deepEqual([new Float32Array([NaN])], [new Float32Array([NaN])]),
]);

line("bigint", [
  deepEqual(BigInt(5), BigInt(5)),
  deepEqual(BigInt(5), BigInt(6)),
  deepEqual([BigInt(1)], [BigInt(1)]),
]);

const i1 = new Sq(2);
const i2 = new Sq(2);
const i3 = new Sq(3);
line("interfaces", [deepEqual(i1, i2), deepEqual(i1, i3)]);

const o1 = { k: [1, 2], m: "x" };
const o2 = { k: [1, 2], m: "x" };
const o3 = { k: [1, 3], m: "x" };
const c1 = [new P(1, "a"), { k: new Date(3) }];
const c2 = [new P(1, "a"), { k: new Date(3) }];
const c3 = [new P(1, "a"), { k: new Date(4) }];
const cls = new P(1, "a");
const lit = { x: 1, y: "a" };
const z1 = -0;
const z2 = 0;
const b1 = BigInt(7);
const b2 = BigInt(7);
const b3 = BigInt(8);
const d1 = new Date(NaN);
const d2 = new Date(NaN);
line("any", [
  deepEqual(o1, o2),
  deepEqual(o1, o3),
  deepEqual(c1, c2),
  deepEqual(c1, c3),
  deepEqual(cls, lit),
  deepEqual(z1, z2),
  deepEqual(b1, b2),
  deepEqual(b1, b3),
  deepEqual(d1, d2),
]);

const k1 = { a: 1, b: { c: [1, 2], d: "x" } };
const k2 = { b: { d: "x", c: [1, 2] }, a: 1 };
const k3 = { b: { d: "y", c: [1, 2] }, a: 1 };
const k4 = { a: 1 };
const k5 = { a: 1, c: 2 };
const sm1 = new Map([["a", 1], ["b", 2]]);
const sm2 = new Map([["b", 2], ["a", 1]]);
const sm3 = new Map([["b", 3], ["a", 1]]);
const sm4 = new Map([["c", 3], ["b", 2], ["a", 1]]);
sm4.delete("c");
line("any keys", [
  deepEqual(k1, k2),
  deepEqual(k1, k3),
  deepEqual(k4, k5),
  deepEqual(k5, k4),
  deepEqual(sm1, sm2),
  deepEqual(sm1, sm3),
  deepEqual(sm2, sm4),
  deepEqual([k1, sm1], [k2, sm2]),
]);

const big1 = {};
const big2 = {};
const big3 = {};
const bm1 = new Map();
const bm2 = new Map();
for (let i = 0; i < 40; i++) {
  big1["k" + String(i)] = i;
  big2["k" + String(39 - i)] = 39 - i;
  big3["k" + String(39 - i)] = i == 5 ? 0 : 39 - i;
  bm1.set("k" + String(i), i);
  bm2.set("k" + String(39 - i), 39 - i);
}
const bg1 = big1;
const bg2 = big2;
const bg3 = big3;
const bma = bm1;
const bmb = bm2;
line("any large", [deepEqual(bg1, bg2), deepEqual(bg1, bg3), deepEqual(bma, bmb)]);

// A live `""` key against a map or record whose deleted entry also lists as `""`.
const e1 = new Map([["x", 1], ["y", 2]]);
e1.delete("x");
e1.set("", 1);
const e2 = new Map([["", 1], ["y", 2]]);
const er1 = { x: 1, y: 2 };
delete er1["x"];
er1[""] = 1;
const er2 = { "": 1, y: 2 };
const ea = e1;
const eb = e2;
const ec = er1;
const ed = er2;
line("any empty key", [deepEqual(eb, ea), deepEqual(ea, eb), deepEqual(ed, ec), deepEqual(ec, ed)]);
