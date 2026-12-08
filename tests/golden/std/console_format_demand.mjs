// The Node twin of tests/golden/std/console_format_demand.velt: `console.log` with a format string
// known only when the program runs, in a `catch` of an async function whose `try` awaits
// `catchPanic`. Node has no `catchPanic`: it is `await run()` here, as nothing in the test panics.
class PanicError extends Error {}

async function catchPanic(run) {
  return await run();
}

async function report(label, run) {
  try {
    console.log(label, "result", await catchPanic(run));
  } catch (e) {
    const why = e instanceof PanicError ? e.message.split(" at ")[0] : "";
    console.log(label, "caught", e instanceof PanicError, why);
  }
}

async function main() {
  await report("ok", async () => "a");
  await report("%s!", async () => 2);
  console.log("done");
}

await main();
