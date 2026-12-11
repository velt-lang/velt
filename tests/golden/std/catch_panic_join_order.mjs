// Node twin of catch_panic_join_order.velt: prints its .out. `catchPanic` is the body's call and
// an `await` of its promise, `afterFirstRun` called right after the call.
async function catchPanic(body, afterFirstRun) {
  const p = body();
  if (afterFirstRun !== undefined) {
    afterFirstRun();
  }
  return await p;
}

async function steps(label, n) {
  console.log(`${label}: start`);
  for (let i = 1; i <= n; i++) {
    await null;
    console.log(`${label}: after step ${i}`);
  }
  return `${label} done`;
}

async function wrapped(label, n) {
  return await catchPanic(async () => await steps(label, n));
}

async function main() {
  console.log("-- two");
  console.log(
    (
      await Promise.all([
        catchPanic(async () => await steps("a1", 2)),
        catchPanic(async () => await steps("a2", 2)),
      ])
    ).join(", "),
  );
  console.log("-- two, afterFirstRun");
  console.log(
    (
      await Promise.all([
        catchPanic(async () => await steps("b1", 2), () => console.log("first run: b1")),
        catchPanic(async () => await steps("b2", 2), () => console.log("first run: b2")),
      ])
    ).join(", "),
  );
  console.log("-- three, one with afterFirstRun");
  console.log(
    (
      await Promise.all([
        catchPanic(async () => await steps("c1", 1)),
        catchPanic(async () => await steps("c2", 2), () => console.log("first run: c2")),
        catchPanic(async () => await steps("c3", 1)),
      ])
    ).join(", "),
  );
  console.log("-- a call of the program's first");
  console.log(
    (await Promise.all([steps("d1", 2), catchPanic(async () => await steps("d2", 2))])).join(", "),
  );
  console.log("-- catchPanic first, then a call that catches");
  console.log(
    (await Promise.all([catchPanic(async () => await steps("e1", 2)), wrapped("e2", 2)])).join(
      ", ",
    ),
  );
  console.log("-- allSettled");
  const settled = await Promise.allSettled([
    catchPanic(async () => await steps("f1", 2)),
    catchPanic(async () => await steps("f2", 2)),
  ]);
  console.log(settled.map((s) => s.status).join(", "));
  console.log("-- race");
  console.log(
    await Promise.race([
      catchPanic(async () => await steps("g1", 1)),
      catchPanic(async () => await steps("g2", 2)),
    ]),
  );
  await null;
  await null;
  console.log("-- nested");
  console.log(
    await catchPanic(
      async () =>
        (
          await Promise.all([
            catchPanic(async () => await steps("h1", 2), () => console.log("first run: h1")),
            catchPanic(async () => await steps("h2", 1)),
          ])
        ).join(", "),
      () => console.log("first run: outer"),
    ),
  );
  console.log("-- an array built first");
  const jobs = [
    catchPanic(async () => await steps("i1", 2)),
    catchPanic(async () => await steps("i2", 2)),
  ];
  console.log("built");
  console.log((await Promise.all(jobs)).join(", "));
  console.log("-- catchPanic in a sibling's body");
  console.log((await Promise.all([inner("j1"), steps("j2", 1), inner("j3")])).join(", "));
}

async function inner(label) {
  return await catchPanic(
    async () => await steps(label, 1),
    () => console.log(`first run: ${label}`),
  );
}

main();
