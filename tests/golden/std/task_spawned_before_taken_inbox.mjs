// Node twin of tests/golden/std/task_spawned_before_taken_inbox.velt: `spawn` starts the task (a
// call), `yieldNow` is a `setImmediate` turn, a channel a list of waiting receivers, and the
// waker on another worker an immediate that sends to both.

const spawn = (p) => p;
const yieldNow = () => new Promise((r) => setImmediate(r));

function channel() {
  const waiting = [];
  return {
    receive: () => new Promise((r) => waiting.push(r)),
    trySend: (v) => waiting.shift()?.(v),
  };
}

function spin(ms) {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

const order = [];
const spawned = [];

async function x(i) {
  order.push(`x${i}`);
}

async function ta(ch, i) {
  await ch.receive();
  order.push(`A${i}`);
  spawned.push(spawn(x(i)));
}

async function tb(ch, i) {
  await ch.receive();
  order.push(`B${i}`);
}

const waker = (a, b) =>
  new Promise((r) =>
    setImmediate(() => {
      a.trySend(1);
      b.trySend(2);
      r();
    }),
  );

async function main() {
  let good = 0;
  const rounds = 40;
  for (let i = 0; i < rounds; i++) {
    const a = channel();
    const b = channel();
    const pa = spawn(ta(a, i));
    const pb = spawn(tb(b, i));
    await yieldNow();
    const w = waker(a, b);
    spin(5);
    await w;
    await pa;
    await pb;
    for (const s of spawned) {
      await s;
    }
    spawned.length = 0;
    const n = order.length;
    if (order[n - 3] === `A${i}` && order[n - 2] === `x${i}` && order[n - 1] === `B${i}`) {
      good++;
    } else {
      console.log(`round ${i}: ${order.slice(n - 3).join(" ")}`);
    }
  }
  console.log(`spawned first in ${good} of ${rounds}`);
}

main();
