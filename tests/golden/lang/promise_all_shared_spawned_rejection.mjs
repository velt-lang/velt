// The Node twin of promise_all_shared_spawned_rejection.velt: a spawn is the promise itself.
const yieldNow = () => new Promise((resolve) => setImmediate(resolve));
const spawn = (p) => p;
class Failed extends Error {}

async function hot(name, x) {
  await yieldNow();
  if (x < 0) {
    throw new Failed(name);
  }
  return x;
}

async function late(name, x) {
  for (let i = 0; i < 20; i++) {
    await yieldNow();
  }
  if (x < 0) {
    throw new Failed(name);
  }
  return x;
}

function wait(ms) {
  const start = performance.now();
  while (performance.now() - start < ms) {}
}

async function main() {
  try {
    const d = [spawn(hot("s1", -1)), spawn(hot("s2", 3)), spawn(hot("s3", -2))];
    wait(100);
    await Promise.all(d);
    console.log(d.length);
  } catch (e) {
    console.log("caught", (e).message);
  }
  try {
    const d = [spawn(hot("t1", -1)), spawn(late("t2", -2))];
    wait(100);
    await Promise.all(d);
    console.log(d.length);
  } catch (e) {
    console.log("caught", (e).message);
  }
  const ws = [spawn(hot("u1", 1)), spawn(hot("u2", 2))];
  const xs = await Promise.all(ws);
  console.log(xs.length, ws.length);
  for (let i = 0; i < 40; i++) {
    await yieldNow();
  }
  wait(100);
  console.log("end");
}

main();
