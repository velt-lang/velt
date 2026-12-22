// Node twin of record_spread_defined_await_any.velt.
function split(p) { const { a, ...rest } = p; return { ...rest }; }
async function later(n) { return n; }
async function main() {
  const r = { a: 1, b: 2 };
  Object.defineProperty(r, "h", { value: 9, enumerable: false, writable: true, configurable: true });
  const s = split({ a: 1, b: 2, c: 3 });
  const p = later(5);
  const v = await p.then((x) => x + 1);
  console.log(JSON.stringify(s), JSON.stringify({ ...r }), v);
}
main();
