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

async function long(go, fails) {
  await go;
  if (fails) {
    throw new Error("late");
  }
  return 1;
}

async function ticker(woken, name, ran) {
  await woken.receive();
  ran.push(name);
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

async function claim(q, ran) {
  try {
    await q;
    ran.push("resolved");
  } catch (e) {
    ran.push("caught");
  }
}

async function run(fails) {
  const ran = [];
  const go = Promise.withResolvers();
  const a = channel();
  const b = channel();
  const c = channel();
  const q = long(go.promise, fails);
  const ta = spawn(ticker(a, "A", ran));
  const tb = spawn(ticker(b, "B", ran));
  const tc = spawn(ticker(c, "C", ran));
  await yieldNow();
  const w = spawn(waker(a, b, c));
  const tq = spawn(claim(q, ran));
  go.resolve();
  await w;
  await ta;
  await tb;
  await tc;
  await tq;
  return ran.join(" ");
}

async function rounds(fails) {
  const orders = [];
  for (let i = 0; i < 20; i++) {
    const order = await run(fails);
    if (!orders.includes(order)) {
      orders.push(order);
    }
  }
  for (const order of orders) {
    console.log(order);
  }
}

async function main() {
  await spawn(rounds(false));
  await spawn(rounds(true));
  console.log("after");
}

main();
