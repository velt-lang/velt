// A program with timers and no `spawn` has one worker (#7066): a timer that comes due while the
// code of `main` computes waits for it, as in Node, and so does what an `await` goes on with.
function computes(ms) {
  const until = Date.now() + ms;
  while (Date.now() < until) {}
}

async function first() {
  await Promise.resolve();
  console.log("a step of first");
  return "first";
}

async function main() {
  setTimeout(() => console.log("10 ms"), 10);
  setTimeout(() => console.log("1 ms"), 1);
  const p = first();
  computes(50);
  console.log("computed");
  console.log(await p);
  const slow = new Promise((resolve) => setTimeout(() => resolve("slow"), 20));
  computes(50);
  console.log("computed again");
  console.log(await Promise.race([slow, p]));
  console.log(await slow);
}

await main();
