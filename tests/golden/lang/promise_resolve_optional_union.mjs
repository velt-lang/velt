// The Node twin of tests/golden/lang/promise_resolve_optional_union.velt; its .out is what Node 22 prints.
// `Promise.resolve(x)` of an `x: A | Promise<A>` where `A` holds `null` or `undefined` (#4801):
// a promise member is the result itself and any other value, the nothing included, is
// resolved into one, so the call is a `Promise<A>` as in TypeScript.
class VN {
  t = "vn";
}

async function g(n) {
  return n > 1 ? n : n > 0 ? new VN() : null;
}
async function h() {
  return undefined;
}
function f(x) {
  return Promise.resolve(x);
}
function infer(x) {
  return Promise.resolve(x);
}
function show(a) {
  if (a === null) return "null";
  if (a instanceof VN) return "VN " + a.t;
  return typeof a + " " + a;
}
async function main() {
  console.log(show(await f(g(5))));
  console.log(show(await f(g(1))));
  console.log(show(await f(g(0))));
  console.log(show(await f("s")));
  console.log(show(await f(null)));
  console.log(show(await f(7)));
  const r = await infer(h());
  console.log(r === undefined ? "undefined" : r);
  const s = await infer(true);
  console.log(s === undefined ? "undefined" : s);
  const u = await infer(undefined);
  console.log(u === undefined ? "undefined" : u);
  const n = await f(g(9));
  if (typeof n === "number") console.log(n + 1);
}
main();
