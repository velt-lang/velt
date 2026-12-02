// The Node twin of tests/golden/std/typed_array_any_keys.velt.
class Tagged extends Uint8Array {
  tag = "";
}
class Own extends Uint8Array {
  toJSON() {
    return { own: 1 };
  }
}
class Short extends Uint8Array {
  get length() {
    return 1;
  }
}
function main() {
  const t = new Tagged([4, 5]);
  t.tag = "a";
  const a = t;
  const s = new Short([1, 2, 3]);
  const u = new Uint8Array([1, 2]);
  const f = new Float64Array([0.5, NaN]);
  console.log(u[0], u[1], u[2], u[-1], u[0.5], u["1"], u["01"], u.length);
  console.log(Object.keys(a), Object.keys(s), Object.keys(new Int8Array(0)));
  console.log(Object.entries(f), { ...u });
  const ks = [];
  for (const k in a) {
    ks.push(k);
  }
  console.log(ks.join(","));
  console.log(JSON.stringify(a), JSON.stringify({ t: a, f: f }), JSON.stringify([s]));
  console.log(a.tag, s[2], s.length);
  const o = new Own([1]);
  console.log(JSON.stringify(o), JSON.stringify({ o: o }));
  // Typed `ArrayBufferView` (std's `BufferView`), then held as `any`: read as the object's class.
  const views = [new Uint8Array([7, 8]), new DataView(new ArrayBuffer(2))];
  const v0 = views[0];
  const v1 = views[1];
  console.log(v0[1], v0["0"], Object.keys(v0), String(v0), v1[0], Object.keys(v1), String(v1));
}
main();
