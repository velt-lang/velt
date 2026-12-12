// The Node twin of tests/golden/lang/promise_settled_any_tuple_order.velt; its .out is what Node 22 prints.
// `Promise.allSettled`, `Promise.any` and `Promise.race` of mixed elements (#754) settle at the
// microtask Node's do, interleaved with a chain of reactions.
async function num(n) { return n; }
async function str(s) { return s; }
async function fail() { throw new Error("f"); }
async function main() {
  const log = [];
  const settled = Promise.allSettled([num(1), str("a"), fail()]).then((r) => { log.push("settled " + r.map((x) => x.status).join(",")); });
  const any = Promise.any([fail(), str("b"), 2]).then((v) => { log.push("any " + v); });
  const race = Promise.race([str("c"), num(3)]).then((v) => { log.push("race " + v); });
  Promise.resolve().then(() => log.push("t1")).then(() => log.push("t2")).then(() => log.push("t3")).then(() => log.push("t4"));
  await settled; await any; await race;
  await new Promise((r) => setTimeout(r, 1));
  console.log(log.join(" | "));
}
main();
