// 10M getStore() reads inside one AsyncLocalStorage run, and fanout_all with each task reading
// the store (context_get.velt).
const { AsyncLocalStorage } = require("node:async_hooks");

const store = new AsyncLocalStorage();

async function task(round, i) {
  return (round * 1000 + i + (store.getStore() ?? 0)) % 7919;
}

function reads(n) {
  let total = 0;
  for (let i = 0; i < n; i++) {
    total += store.getStore() ?? 0;
  }
  return total;
}

async function fanout() {
  let total = 0;
  for (let round = 0; round < 1000; round++) {
    const ps = [];
    for (let i = 0; i < 1000; i++) {
      ps.push(task(round, i));
    }
    const rs = await Promise.all(ps);
    for (const r of rs) {
      total += r;
    }
  }
  return total;
}

async function main() {
  console.log(store.run(3, () => reads(10_000_000)));
  console.log(await store.run(3, () => fanout()));
}
main();
