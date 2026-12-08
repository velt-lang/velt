// Node twin of tests/golden/std/task_spawned_before_timer_input.velt: `spawn` starts the task (a
// call), `yieldNow` is a `setImmediate` turn, `sleep` a timer.

const spawn = (p) => p;
const yieldNow = () => new Promise((r) => setImmediate(r));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function spin(ms) {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

const order = [];
const slept = [];

async function timed(i) {
  slept.push(performance.now());
  await sleep(1);
  order.push(`t${i}`);
}

async function started(i) {
  order.push(`s${i}`);
}

async function main() {
  let first = 0;
  let checked = 0;
  const rounds = 130;
  for (let i = 0; i < rounds; i++) {
    const t = spawn(timed(i));
    await yieldNow();
    const covered = i < slept.length && performance.now() - slept[i] < 0.5;
    spin(2);
    const s = spawn(started(i));
    await t;
    await s;
    if (covered) {
      checked++;
      if (order[order.length - 2] === `s${i}`) {
        first++;
      }
    }
  }
  console.log(`spawned first in every round checked: ${first === checked}`);
  console.log(`rounds checked: ${checked >= 100 ? "at least 100" : checked}`);
}

main();
