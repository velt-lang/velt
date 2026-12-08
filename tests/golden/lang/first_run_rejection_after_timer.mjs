// Node twin of first_run_rejection_after_timer.velt.
async function bad() {
  throw new Error("first run");
}

function wait(ms) {
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

async function main() {
  console.log("start");
  const p = bad();
  console.log("stored");
  await wait(10);
  console.log("after the timer");
  console.log(await p);
}
main();
