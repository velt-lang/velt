// Node twin of tests/golden/std/task_yield_round_write_timer.velt: `spawn` starts the task (a
// call), `yieldNow` is a `setImmediate` turn, `sleep` a timer.

const spawn = (p) => p;
const yieldNow = () => new Promise((r) => setImmediate(r));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function spin(ms) {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

const N = 7;
const ROUNDS = 100;
let inRound = 0;
let midRound = 0;
let fired = 0;
let done = false;

async function yielder(id) {
  for (let r = 0; r < ROUNDS; r++) {
    inRound++;
    if (inRound === N) {
      inRound = 0;
    }
    if (id === 3) {
      console.log(`round ${r}`);
    }
    if (id === 0 && r % 5 === 0) {
      spin(1.2);
    }
    await yieldNow();
  }
}

async function timers() {
  while (!done) {
    await sleep(1);
    fired++;
    if (inRound !== 0) {
      midRound++;
    }
  }
}

async function main() {
  const t = spawn(timers());
  const ys = [];
  for (let i = 0; i < N; i++) {
    ys.push(spawn(yielder(i)));
  }
  for (const y of ys) {
    await y;
  }
  done = true;
  await t;
  console.log(`timer wakes in the middle of a round: ${midRound}; the timer fired: ${fired > 0}`);
}

main();
