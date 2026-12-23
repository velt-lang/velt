// The Node twin of promise_all_shared_spawned_rejection.velt: a spawn is the promise itself. Node
// ends the program when a rejection has no handler at the end of a turn, where a spawned task's is
// its join handle's, so here `main` joins without waiting for the children to finish.
const yieldNow = () => new Promise((resolve) => setImmediate(resolve));
const spawn = (p) => p;
class Failed extends Error {}
let caught = false;

async function hot(name, x) {
  await yieldNow();
  if (x < 0) {
    throw new Failed(name);
  }
  return x;
}

async function late(name, x) {
  while (!caught) {
    await yieldNow();
  }
  if (x < 0) {
    throw new Failed(name);
  }
  return x;
}

async function main() {
  try {
    const d = [spawn(hot("s", -1)), spawn(hot("ok", 3)), spawn(hot("s", -2))];
    await Promise.all(d);
    console.log(d.length);
  } catch (e) {
    console.log("caught", (e).message);
  }
  try {
    const d = [spawn(hot("t1", -1)), spawn(late("t2", -2))];
    await Promise.all(d);
    console.log(d.length);
  } catch (e) {
    console.log("caught", (e).message);
  }
  caught = true;
  const ws = [spawn(hot("u1", 1)), spawn(hot("u2", 2))];
  const xs = await Promise.all(ws);
  console.log(xs.length, ws.length);
  for (let i = 0; i < 40; i++) {
    await yieldNow();
  }
  console.log("end");
}

main();
