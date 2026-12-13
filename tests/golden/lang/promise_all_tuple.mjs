// The Node twin of tests/golden/lang/promise_all_tuple.velt; its .out is what Node 22 prints.
// `Promise.all` and `Promise.race` over elements of different value types, or with values that
// are no promises (#754): `Promise.all([a, b])` is a promise of the tuple `[A, B]`, each element
// keeping its own type, and `Promise.race` one of the union. A value is `Promise.resolve(x)`'s
// (a `T | Promise<T>` gives a `T`), a `Promise<void>` gives `undefined`, the elements are
// evaluated in order, and a rejection is caught with its class. Promises of one value type keep
// the array form.
class LookupError extends Error {
  code = 404;
}
const seen = [];
async function num(n) {
  seen.push("num " + n);
  return n * 2;
}
async function str(s) {
  seen.push("str " + s);
  if (s === "bad") throw new LookupError("missing " + s);
  return s + "!";
}
function value(s) {
  seen.push("value " + s);
  return s;
}
function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
async function yes() {
  return true;
}
async function late() {
  await sleep(20);
  return "late";
}
async function page(template, url) {
  const [html, size] = await Promise.all([typeof template === "function" ? template(url) : template, num(url.length)]);
  return html.toUpperCase() + " " + size;
}

async function main() {
  const [a, b] = await Promise.all([num(2), str("x")]);
  console.log(a + 1, b.length);
  const [c, d] = await Promise.all([value("v"), num(3)]);
  console.log(c.length, d + 1);
  const t = await Promise.all([sleep(1), num(5), "lit", 7]);
  console.log(t[0], t[1], t[2], t[3], t.length);
  try {
    await Promise.all([num(1), str("bad")]);
  } catch (e) {
    console.log("caught", e instanceof LookupError ? e.code : "other");
  }
  const same = await Promise.all([num(1), num(2)]);
  console.log(same.length, same[0] + same[1]);
  console.log(await page("plain", "/abc"));
  console.log(await page(async (u) => "t(" + u + ")", "/xy"));
  console.log(seen.join(", "));
  console.log(await Promise.race([sleep(50), yes()]));
  const r = await Promise.race([sleep(1), late()]);
  console.log(r, r === undefined);
  console.log(await Promise.race([late(), 5]));
}
main();
