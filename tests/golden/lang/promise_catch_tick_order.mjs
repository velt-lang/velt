// The Node twin of tests/golden/lang/promise_catch_tick_order.velt; its .out is what Node 22 prints.
async function failN() {
  throw new Error("n");
}

async function okN() {
  return 1;
}

async function work(fail) {
  if (fail) throw new Error("w");
}

async function main() {
  const log = [];
  await Promise.all([
    failN().catch(() => "a").then((v) => { log.push("A " + v); }),
    failN().catch(async () => "b").then((v) => { log.push("B " + v); }),
    okN().catch(async () => "c").then((v) => { log.push("C " + v); }),
    work(true).catch(() => 5).then((v) => { log.push("D " + v); }),
    work(true).catch(async () => 6).then((v) => { log.push("E " + v); }),
    work(false).catch(async () => 7).then((v) => { log.push("F " + v); }),
    failN().catch(() => null).then((v) => { log.push("G " + v); }),
    failN().catch(() => 9).then((v) => { log.push("H " + v); }),
    failN().catch(() => Promise.resolve("i")).then((v) => { log.push("I " + v); }),
    okN().then((v) => v + 1).then((v) => { log.push("J " + v); }),
    work(true).catch(() => null).then((v) => { log.push("K " + v); }),
    work(false).catch(() => null).then((v) => { log.push("L " + v); }),
  ]);
  console.log(log.join(", "));
}

main();
