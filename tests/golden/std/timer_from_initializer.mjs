// The Node twin of tests/golden/std/timer_from_initializer.velt; its .out is what Node 22 prints.
// `HOLD_MS=20` busy-waits after the module's code, before `main()`, as the golden's pause holds
// `main`'s root: the order stays the same.

async function nothing() {}

async function note(tag) {
  console.log(`${tag} sync`);
  await nothing();
  console.log(`${tag} later`);
}

function arm() {
  setTimeout(async () => {
    console.log("init timer");
  }, 1);
  const p = note("init call");
  return 1;
}

const armed = arm();

const hold = Number(process.env.HOLD_MS ?? 0);
const until = Date.now() + hold;
while (Date.now() < until) {}

async function main() {
  console.log(`main ${armed}`);
  await new Promise((resolve) => {
    setTimeout(async () => {
      console.log("main timer");
      resolve();
    }, 1);
  });
  console.log("end");
}
main();
