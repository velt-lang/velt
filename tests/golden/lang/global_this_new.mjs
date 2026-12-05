// The Node twin of tests/golden/lang/global_this_new.velt (the same program without its types).
class Error {
  message = "own";
}

function made(Map) {
  const m = new globalThis.Map();
  m.set("k", Map);
  return `${m.size} ${m.get("k")}`;
}

function main() {
  const m = new globalThis.Map();
  const e = new globalThis.Error("m");
  const d = new globalThis.Date(0);
  console.log(m.size, e.message, d.getTime());
  console.log(new Error().message, e instanceof globalThis.Error);
  const s = new globalThis.Set([1, 2, 2]);
  console.log(s.size, made(7));
  const xs = new globalThis.Array(3).fill(0);
  console.log(xs.length, new globalThis.Uint8Array(2).length);
  const p = new globalThis.Promise((resolve) => resolve(5));
  p.then((v) => console.log("promise", v));
}
main();
