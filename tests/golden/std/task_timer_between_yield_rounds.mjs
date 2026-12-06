// Node twin of tests/golden/std/task_timer_between_yield_rounds.velt: `spawn` starts the task (a
// call), `yieldNow` is a `setImmediate` turn, `sleep` a timer.

const spawn = (p) => p;
const yieldNow = () => new Promise((r) => setImmediate(r));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function spin(ms) {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

let log = [];

async function yielder(name, n, spinMs) {
  for (let i = 0; i < n; i++) {
    await yieldNow();
    log.push(`${name}${i}`);
    if (spinMs > 0) {
      spin(spinMs);
    }
  }
}

async function sleeper() {
  await sleep(12);
  log.push("S");
}

function between(name, size, latest) {
  let steps = 0;
  let at = -1;
  for (const s of log) {
    if (s === name) {
      if (at >= 0) {
        return false;
      }
      at = steps;
    } else if (!s.startsWith("T") && s !== "S") {
      steps++;
    }
  }
  return at >= 0 && at % size === 0 && at <= latest * size;
}

async function phases() {
  const runs = 3;
  let one = 0;
  let slept = 0;
  let two = 0;
  let alone = 0;
  for (let r = 0; r < runs; r++) {
    log = [];
    await yieldNow();
    setTimeout(() => {
      log.push("T");
    }, 12);
    const a1 = spawn(yielder("a", 4, 8));
    const b1 = spawn(yielder("b", 4, 0));
    const c1 = spawn(yielder("c", 4, 0));
    await a1;
    await b1;
    await c1;
    await sleep(20);
    if (between("T", 3, 2)) {
      one++;
    }
    log = [];
    await yieldNow();
    const s = spawn(sleeper());
    const a2 = spawn(yielder("a", 4, 8));
    const b2 = spawn(yielder("b", 4, 0));
    const c2 = spawn(yielder("c", 4, 0));
    await a2;
    await b2;
    await c2;
    await s;
    if (between("S", 3, 2)) {
      slept++;
    }
    log = [];
    await yieldNow();
    setTimeout(() => {
      log.push("T0");
    }, 0);
    setTimeout(() => {
      log.push("T14");
    }, 14);
    const g3 = spawn(yielder("g", 4, 0));
    const p3 = spawn(yielder("p", 4, 8));
    spin(3);
    await g3;
    await p3;
    await sleep(10);
    if (log[0] === "T0" && between("T14", 2, 2)) {
      two++;
    }
    log = [];
    await yieldNow();
    setTimeout(() => {
      log.push("T14");
    }, 14);
    const g4 = spawn(yielder("g", 4, 0));
    const p4 = spawn(yielder("p", 4, 8));
    spin(3);
    await g4;
    await p4;
    await sleep(10);
    if (between("T14", 2, 2)) {
      alone++;
    }
  }
  console.log(`setTimeout between rounds: ${one} of ${runs}`);
  console.log(`sleep between rounds: ${slept} of ${runs}`);
  console.log(`two timers between rounds: ${two} of ${runs}`);
  console.log(`one timer between rounds: ${alone} of ${runs}`);
}

async function main() {
  await spawn(phases());
}

main();
