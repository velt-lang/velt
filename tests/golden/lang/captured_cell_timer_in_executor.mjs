// The Node twin of captured_cell_timer_in_executor.velt.

async function waits() {
  const s = new AbortController().signal;
  let fired = false;
  await new Promise((resolve) => {
    setTimeout(() => {
      fired = true;
      resolve();
    }, 5);
  });
  return `${s.aborted}/${fired}`;
}

async function counts() {
  const s = AbortSignal.timeout(1000);
  let ticks = 0;
  let last = "";
  await new Promise((resolve) => {
    ticks = ticks + 1;
    setTimeout(() => {
      ticks = ticks + 10;
      last = `seen ${ticks}`;
      resolve();
    }, 1);
  });
  return `${s.aborted} ${ticks} ${last}`;
}

async function main() {
  console.log(await waits());
  console.log(await counts());
}

main();
