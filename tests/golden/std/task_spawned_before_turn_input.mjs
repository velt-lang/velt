// Node twin of tests/golden/std/task_spawned_before_turn_input.velt: `spawn` starts the task (a
// call), `yieldNow` is a `setImmediate` turn, `sleep` a timer.

const spawn = (p) => p;
const yieldNow = () => new Promise((r) => setImmediate(r));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function spin(ms) {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

const order = [];
const spawned = [];

async function x(i) {
  order.push(`x${i}`);
}

async function a(i) {
  await sleep(1);
  order.push(`a${i}`);
  spawned.push(spawn(x(i)));
}

async function b(i) {
  await sleep(1);
  order.push(`b${i}`);
}

async function phases() {
  let first = 0;
  const rounds = 60;
  for (let i = 0; i < rounds; i++) {
    const ta = spawn(a(i));
    const tb = spawn(b(i));
    await yieldNow();
    spin(3);
    await ta;
    await tb;
    for (const s of spawned) {
      await s;
    }
    spawned.length = 0;
    const n = order.length;
    if (order[n - 3] === `a${i}` && order[n - 2] === `x${i}` && order[n - 1] === `b${i}`) {
      first++;
    }
  }
  console.log(`spawned first in ${first} of ${rounds}`);
}

async function main() {
  await spawn(phases());
}

main();
