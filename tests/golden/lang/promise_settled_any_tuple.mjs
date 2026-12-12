// The Node twin of tests/golden/lang/promise_settled_any_tuple.velt; its .out is what Node 22 prints.
// `Promise.allSettled` and `Promise.any` over elements of different value types, or with values
// that are no promises (#754): `allSettled` gives the tuple `[PromiseSettledResult<V0, E>, …]`,
// each element of its own value type, and `any` a promise of the union, rejecting with an
// `AggregateError` when every element rejects.
class LookupError extends Error {
  code = 404;
}
async function num(n) { return n * 2; }
async function str(s) { if (s === "bad") throw new LookupError("missing"); return s + "!"; }
function sleep(ms) { return new Promise((r) => setTimeout(r, ms)); }
async function main() {
  const [a, b, c, d] = await Promise.allSettled([num(2), str("bad"), "v", sleep(1)]);
  console.log(a.status, a.status === "fulfilled" ? a.value + 1 : "-");
  console.log(b.status, b.status === "rejected" ? (b.reason).message : "-");
  console.log(c.status, c.status === "fulfilled" ? c.value.length : "-");
  console.log(d.status, d.status === "fulfilled" ? d.value : "-");
  // Nested: each element's unpack has the type of its own slot.
  const [inner, last] = await Promise.allSettled([Promise.allSettled([num(1), "w"]), str("x")]);
  console.log(JSON.stringify(inner), last.status === "fulfilled" ? last.value : "-");
  const first = await Promise.any([str("bad"), num(4)]);
  console.log(first);
  try { await Promise.any([str("bad"), Promise.reject(new Error("no"))]); } catch (e) { console.log("any", (e).name); }
}
main();
