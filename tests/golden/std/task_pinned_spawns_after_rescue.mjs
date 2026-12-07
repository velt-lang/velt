// Node twin of tests/golden/std/task_pinned_spawns_after_rescue.velt: `spawn` starts the task (a
// call), `yieldNow` is a `setImmediate` turn.

const spawn = (p) => p;
const yieldNow = () => new Promise((r) => setImmediate(r));

function spin(ms) {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

let log = [];

async function started(i) {
  log.push(`s${i}`);
}

async function round() {
  log = [];
  const id = setTimeout(() => {
    log.push("T");
  }, 60000);
  const all = [];
  for (let i = 0; i < 3; i++) {
    all.push(spawn(started(i)));
  }
  spin(30);
  await yieldNow();
  log.push("m");
  for (const p of all) {
    await p;
  }
  clearTimeout(id);
  return log.join(" ");
}

async function phases() {
  for (let r = 0; r < 3; r++) {
    console.log(await round());
  }
}

await spawn(phases());
