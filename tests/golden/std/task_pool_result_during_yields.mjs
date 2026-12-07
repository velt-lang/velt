// Node twin of tests/golden/std/task_pool_result_during_yields.velt: `spawn` starts the task (a
// call), `yieldNow` is a `setImmediate` turn, `stat` is `fs.promises.stat` (libuv's pool).

import { stat } from "node:fs/promises";

const spawn = (p) => p;
const yieldNow = () => new Promise((r) => setImmediate(r));

let yields = 0;
let startedAt = -1;
let resumedAt = -1;
let go = () => {};

function spin(ms) {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

async function waiter() {
  await new Promise((r) => {
    go = r;
  });
  startedAt = yields;
  await stat(".");
  resumedAt = yields;
}

async function yielder() {
  while (resumedAt < 0 && yields < 200) {
    await yieldNow();
    yields++;
    if (yields === 5) {
      go();
    }
    spin(2);
  }
}

async function main() {
  const id = setTimeout(() => {
    console.log("late");
  }, 600000);
  const w = spawn(waiter());
  const y = spawn(yielder());
  await y;
  await w;
  clearTimeout(id);
  const after = resumedAt - startedAt;
  console.log(
    resumedAt >= 0 && after <= 40 ? "resumed a few yields after the call" : `resumed ${after} yields after the call`,
  );
}

main();
