// The Node twin of tests/golden/lang/promise_all_array_join.velt; its .out is what Node 22 prints.
// `Promise.all` and its kin over promises whose value types the array form joins (an option
// next to its payload) keep the array form and its `T[]` (#754): the tuple form applies only
// where the array form fails, so the result takes `push`, array parameters and indexes.
class A {
  n = 1;
}
async function pn() { return undefined; }
async function pm() { return 2; }
async function pan() { return null; }
async function pa() { return new A(); }
function takeN(xs) {
  return xs.length;
}
async function main() {
  const o = await Promise.all([pn(), pm()]);
  o.push(undefined);
  console.log(takeN(o));
  const xs = o;
  let j = 1;
  console.log(o[j], xs[0]);
  const p = await Promise.all([pan(), pa()]);
  p.push(null);
  const second = p[1];
  console.log(p.length, second === null ? "null" : second.n);
  const s = await Promise.allSettled([pn(), pm()]);
  s.push({ status: "fulfilled", value: 5 });
  console.log(s.length, s[j].status);
  const r = await Promise.race([pn(), pm()]);
  console.log(r);
  const y = await Promise.any([pm(), pn()]);
  console.log(y);
  const mixed = await Promise.all([pm(), "s"]);
  console.log(mixed[0] + 1, mixed[1].length);
}
main();
