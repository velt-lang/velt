// The Node twin of tests/golden/lang/promise_all_tuple_order.velt; its .out is what Node 22 prints.
// The tuple form of `Promise.all` (#754) settles at the microtask Node's does, as the array form
// does: its conversions add no reaction of their own. A rejection settles it at the first
// rejected element's reaction.
async function num(n) {
  return n;
}
async function str(s) {
  return s;
}
async function fail() {
  throw new Error("f");
}
async function main() {
  const log = [];
  const all = Promise.all([num(1), str("a"), 3]).then((r) => {
    log.push("all " + r.join(","));
  });
  const same = Promise.all([num(1), num(2)]).then((r) => {
    log.push("same " + r.join(","));
  });
  Promise.resolve()
    .then(() => log.push("t1"))
    .then(() => log.push("t2"))
    .then(() => log.push("t3"))
    .then(() => log.push("t4"));
  await all;
  await same;
  const rejected = Promise.all([str("x"), fail(), num(5)]).catch((e) => {
    log.push("rejected " + (e).message);
  });
  Promise.resolve()
    .then(() => log.push("u1"))
    .then(() => log.push("u2"))
    .then(() => log.push("u3"));
  await rejected;
  await new Promise((resolve) => setTimeout(resolve, 1));
  console.log(log.join(" | "));
}
main();
