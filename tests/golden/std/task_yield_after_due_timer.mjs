// Node twin of tests/golden/std/task_yield_after_due_timer.velt: `spawn` starts the task (a call),
// `yieldNow` is a `setImmediate` turn, `sleep` a timer.

const spawn = (p) => p;
const yieldNow = () => new Promise((r) => setImmediate(r));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function spin(ms) {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

const order = [];
// When the last `timed` began its sleep (`performance.now()`).
const sleptAt = [0];

async function timed(i) {
  sleptAt[0] = performance.now();
  await sleep(3);
  order.push(`t${i}`);
}

async function started(i) {
  order.push(`s${i}`);
}

async function second(i) {
  await Promise.resolve();
  await yieldNow();
  order.push(`b${i}`);
}

async function whenOpen(p, i) {
  await p;
  order.push(`q${i}`);
}

async function inTask(rounds) {
  let n = 0;
  for (let i = 0; i < rounds; i++) {
    const t = spawn(timed(i));
    await yieldNow();
    spin(8);
    await yieldNow();
    order.push(`w${i}`);
    await t;
    const k = order.length;
    if (order[k - 2] === `t${i}` && order[k - 1] === `w${i}`) {
      n++;
    }
  }
  return n;
}

async function phases() {
  let inOrder = 0;
  const rounds = 60;
  for (let i = 0; i < rounds; i++) {
    const t = spawn(timed(i));
    await yieldNow();
    const s = spawn(started(i));
    spin(8);
    await yieldNow();
    order.push(`m${i}`);
    await t;
    await s;
    const n = order.length;
    if (order[n - 3] === `s${i}` && order[n - 2] === `t${i}` && order[n - 1] === `m${i}`) {
      inOrder++;
    }
  }
  console.log(`timer before the yield in ${inOrder} of ${rounds}`);
  let after = 0;
  for (let i = 0; i < rounds; i++) {
    const t = spawn(timed(i));
    const s = spawn(started(i));
    await yieldNow();
    spin(8);
    await yieldNow();
    order.push(`m${i}`);
    await t;
    await s;
    const n = order.length;
    if (order[n - 3] === `s${i}` && order[n - 2] === `t${i}` && order[n - 1] === `m${i}`) {
      after++;
    }
  }
  console.log(`after the spawns ran: timer before the yield in ${after} of ${rounds}`);
  let two = 0;
  let counted = 0;
  for (let i = 0; i < rounds; i++) {
    const t = spawn(timed(i));
    await yieldNow();
    const b = spawn(second(i));
    await yieldNow();
    // A round where the timer may have come due before this yield's timers (a loaded machine
    // stalling the thread for 3 ms) runs it first: `t b m`. Only the rounds where it came due in
    // the spin count.
    const early = performance.now() - sleptAt[0] >= 1;
    spin(8);
    await yieldNow();
    order.push(`m${i}`);
    await t;
    await b;
    const n = order.length;
    if (early) {
      continue;
    }
    counted++;
    if (order[n - 3] === `b${i}` && order[n - 2] === `t${i}` && order[n - 1] === `m${i}`) {
      two++;
    }
  }
  const all = counted > 0 && two === counted ? "every round" : `${two} of ${counted} rounds`;
  console.log(`two yielders: the round, then the timer, in ${all} the spin made it due`);
  let beside = 0;
  for (let i = 0; i < rounds; i++) {
    let open = () => {};
    const p = new Promise((r) => {
      open = r;
    });
    const q = whenOpen(p, i);
    const t = spawn(timed(i));
    await yieldNow();
    spin(8);
    open();
    await yieldNow();
    order.push(`m${i}`);
    await q;
    await t;
    const n = order.length;
    if (order[n - 3] === `q${i}` && order[n - 2] === `t${i}` && order[n - 1] === `m${i}`) {
      beside++;
    }
  }
  console.log(`a promise woken beside the yield: ${beside} of ${rounds}`);
  const w = await spawn(inTask(rounds));
  console.log(`in a spawned task: timer before the yield in ${w} of ${rounds}`);
}

async function main() {
  await spawn(phases());
}

main();
