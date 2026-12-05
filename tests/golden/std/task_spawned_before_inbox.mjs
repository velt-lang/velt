// Node twin of tests/golden/std/task_spawned_before_inbox.velt: `spawn` starts the task (a call),
// `yieldNow` is a `setImmediate` turn, a channel a queue of waiting receivers, and the task on
// another worker a `setImmediate` callback: what it sends comes after the turn's continuations,
// as input from another thread does.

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

async function long(go, fails) {
  await go;
  spin(200);
  if (fails) {
    throw new Error("late");
  }
  return 1;
}

async function ticker(woken, name) {
  await woken.receive();
  console.log(name);
}

function waker(a, b, c) {
  return new Promise((done) =>
    setImmediate(() => {
      a.trySend(1);
      b.trySend(2);
      c.trySend(3);
      done();
    }),
  );
}

async function claim(q) {
  try {
    await q;
    console.log("resolved");
  } catch (e) {
    console.log("caught");
  }
}

async function run(fails) {
  const go = Promise.withResolvers();
  const a = channel();
  const b = channel();
  const c = channel();
  const q = long(go.promise, fails);
  const ta = spawn(ticker(a, "A"));
  const tb = spawn(ticker(b, "B"));
  const tc = spawn(ticker(c, "C"));
  await yieldNow();
  const w = spawn(waker(a, b, c));
  const tq = spawn(claim(q));
  go.resolve();
  await w;
  await ta;
  await tb;
  await tc;
  await tq;
}

async function main() {
  await spawn(run(false));
  await spawn(run(true));
  console.log("after");
}

main();
