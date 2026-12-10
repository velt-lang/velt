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

// A round where the timer may have come due before the spin counts not (the .velt's `early`).
function early() {
  return performance.now() - sleptAt[0] >= 1;
}

class Tally {
  hits = 0;
  counted = 0;

  add(early, hit) {
    if (early) {
      return;
    }
    this.counted++;
    if (hit) {
      this.hits++;
    }
  }

  shown() {
    if (this.counted > 0 && this.hits === this.counted) {
      return "every round";
    }
    return `${this.hits} of ${this.counted} rounds`;
  }
}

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

function ends(want) {
  const n = order.length;
  return want.every((w, k) => order[n - want.length + k] === w);
}

async function inTask(rounds) {
  const tally = new Tally();
  for (let i = 0; i < rounds; i++) {
    const t = spawn(timed(i));
    await yieldNow();
    const late = early();
    spin(8);
    await yieldNow();
    order.push(`w${i}`);
    await t;
    tally.add(late, ends([`t${i}`, `w${i}`]));
  }
  return tally.shown();
}

async function phases() {
  const rounds = 60;
  const first = new Tally();
  for (let i = 0; i < rounds; i++) {
    const t = spawn(timed(i));
    await yieldNow();
    const late = early();
    const s = spawn(started(i));
    spin(8);
    await yieldNow();
    order.push(`m${i}`);
    await t;
    await s;
    first.add(late, ends([`s${i}`, `t${i}`, `m${i}`]));
  }
  console.log(`timer before the yield in ${first.shown()} the spin made it due`);
  const after = new Tally();
  for (let i = 0; i < rounds; i++) {
    const t = spawn(timed(i));
    const s = spawn(started(i));
    await yieldNow();
    const late = early();
    spin(8);
    await yieldNow();
    order.push(`m${i}`);
    await t;
    await s;
    after.add(late, ends([`s${i}`, `t${i}`, `m${i}`]));
  }
  console.log(`after the spawns ran: timer before the yield in ${after.shown()} the spin made it due`);
  const two = new Tally();
  for (let i = 0; i < rounds; i++) {
    const t = spawn(timed(i));
    await yieldNow();
    const b = spawn(second(i));
    await yieldNow();
    const late = early();
    spin(8);
    await yieldNow();
    order.push(`m${i}`);
    await t;
    await b;
    two.add(late, ends([`b${i}`, `t${i}`, `m${i}`]));
  }
  console.log(`two yielders: the round, then the timer, in ${two.shown()} the spin made it due`);
  const beside = new Tally();
  for (let i = 0; i < rounds; i++) {
    let open = () => {};
    const p = new Promise((r) => {
      open = r;
    });
    const q = whenOpen(p, i);
    const t = spawn(timed(i));
    await yieldNow();
    const late = early();
    spin(8);
    open();
    await yieldNow();
    order.push(`m${i}`);
    await q;
    await t;
    beside.add(late, ends([`q${i}`, `t${i}`, `m${i}`]));
  }
  console.log(`a promise woken beside the yield, then the timer, in ${beside.shown()} the spin made it due`);
  const w = await spawn(inTask(rounds));
  console.log(`in a spawned task: timer before the yield in ${w} the spin made it due`);
}

async function main() {
  await spawn(phases());
}

main();
