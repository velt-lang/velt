// The Node twin of tests/golden/std/deep_equal_typed_any.velt (velt/reflect's entries as the
// value's own keys).
import { isDeepStrictEqual as deepEqual } from "node:util";

class Bytes extends Uint8Array {}

class Tagged extends Uint8Array {
  tag = "";
}

class Short extends Uint8Array {
  get length() {
    return 1;
  }
}

function tagged(xs, tag) {
  const t = new Tagged(xs);
  t.tag = tag;
  return t;
}

function eq(x, y) {
  return deepEqual(x, y);
}

function entryCount(v) {
  return Object.keys(v).length;
}

function listed(v) {
  return Object.keys(v).map((k) => `${k}=${v[k]}`).join(" ");
}

function main() {
  const a = new Uint8Array([1, 2]);
  console.log("u8", eq(a, new Uint8Array([1, 2])), eq(a, new Uint8Array([1, 3])), eq(a, new Uint8Array([1, 2, 0])));
  console.log("f64", eq(new Float64Array([1.5, NaN]), new Float64Array([1.5, NaN])), eq(new Float64Array([0]), new Float64Array([-0])));
  console.log("kinds", eq(a, new Int32Array([1, 2])), eq(new Int8Array([-1]), new Uint8Array([255])));
  const base = new Uint8Array([1, 2, 3, 4]);
  const view = base.subarray(1, 3);
  console.log("subarray", eq(view, new Uint8Array([2, 3])), eq(view, new Uint8Array([2, 4])));
  console.log("subclass", eq(new Bytes([5, 6]), new Bytes([5, 6])), eq(new Bytes([5, 6]), new Bytes([5, 7])), eq(new Bytes([5]), new Uint8Array([5])));
  console.log("empty", eq(new Float32Array(0), new Float32Array(0)), eq(new Int8Array(0), new Int8Array([0])));
  const frozen = Object.freeze({ data: new Int16Array([-1, 2]) });
  console.log("frozen", eq(frozen, { data: new Int16Array([-1, 2]) }), eq(frozen, { data: new Int16Array([-1, 3]) }));
  const m1 = new Map([["k", new Uint16Array([7])]]);
  const m2 = new Map([["k", new Uint16Array([7])]]);
  const m3 = new Map([["k", new Uint16Array([8])]]);
  console.log("map", eq(m1, m2), eq(m1, m3));
  const s1 = new Set([new Uint32Array([9])]);
  const s2 = new Set([new Uint32Array([9])]);
  const s3 = new Set([new Uint32Array([10])]);
  console.log("set", deepEqual(s1, s2), deepEqual(s1, s3));
  console.log("nested", eq([{ a: new Uint8ClampedArray([300]) }], [{ a: new Uint8ClampedArray([255]) }]), eq([new Float64Array([0])], [new Float64Array([-0])]));
  console.log("buffer", eq(Buffer.from([1, 2]), Buffer.from([1, 2])), eq(Buffer.from([1, 2]), Buffer.from([1, 3])));
  console.log("listed", listed(new Float64Array([0.5, -2])), "|", listed(view), "|", listed(new Int8Array(0)));
  const t1 = tagged([4, 5], "a");
  const t2 = tagged([4, 5], "b");
  const t3 = tagged([4, 5], "a");
  console.log("own field", eq(t1, t2), eq(t1, t3), listed(t1));
  const h1 = new Short([1, 2, 3]);
  const h2 = new Short([1, 9, 9]);
  const h3 = new Short([1, 2, 3]);
  console.log("own length", entryCount(h1), eq(h1, h2), eq(h1, h3), listed(h1));
  console.log("json", JSON.stringify(a), JSON.stringify({ v: view }));
}
main();
