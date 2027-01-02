const spawn = (p) => p;
// Two shared promises reject in one turn: one held in module state, whose report waits for the
// turn's end, and after it one of a task that uses no module state. The first is reported.
const held = {};

async function soon(what, n) {
  for (let i = 0; i < n; i++) {
    await Promise.resolve(0);
  }
  throw new Error(what);
}

async function first() {
  held["p"] = soon("first", 1);
}

async function second() {
  const p = soon("second", 6);
  const both = [p, p];
  await new Promise((r) => setTimeout(() => r(), 50));
  console.log(both.length);
}

async function main() {
  const x = spawn(first());
  const y = spawn(second());
  await x;
  await y;
}

console.log("start");
await main();
