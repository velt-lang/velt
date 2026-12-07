// Node twin of catch_panic_body_order.velt: prints its .out. `catchPanic` is the body's call and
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

async function other() {
  await null;
  console.log("other: after step 1");
  await null;
  console.log("other: after step 2");
}

async function throwsEarly() {
  throw new Error("before any wait");
}

async function throwsLate() {
  await null;
  throw new Error("after a wait");
}

async function main() {
  console.log(await catchPanic(async () => await steps("alone", 2), () => console.log("first run: alone")));
  const held = async () => await steps("held", 1);
  console.log(await catchPanic(held, () => console.log("first run: held")));
  let count = 0;
  console.log(
    await catchPanic(
      async () => {
        count++;
        await null;
        count++;
        return `count ${count}`;
      },
      () => console.log(`first run: count ${count}`),
    ),
  );
  console.log(
    await catchPanic(
      async () => await catchPanic(async () => await steps("inner", 1), () => console.log("first run: inner")),
      () => console.log("first run: outer"),
    ),
  );
  console.log(await catchPanic(async () => await steps("never", 0), () => console.log("first run: never")));
  const o = other();
  console.log(await catchPanic(async () => await steps("waits", 2), () => console.log("first run: waits")));
  await o;
  const stored = catchPanic(async () => await steps("stored", 1), () => console.log("first run: stored"));
  console.log("after the stored call");
  console.log(await stored);
  const sync = await catchPanic(() => {
    const p = steps("sync", 1);
    console.log("sync body: between");
    return p;
  }, () => console.log("first run: sync"));
  console.log(sync);
  console.log(
    await catchPanic(
      async () => await steps("queues", 3),
      () => {
        console.log("first run: queues");
        Promise.resolve(0).then(() => console.log("queued: then"));
        queueMicrotask(() => console.log("queued: microtask"));
      },
    ),
  );
  console.log(
    await catchPanic(
      async () => {
        queueMicrotask(() => console.log("body queued: microtask"));
        return await steps("body queues", 2);
      },
      () => console.log("first run: body queues"),
    ),
  );
  console.log(
    await catchPanic(
      async () => {
        const v = await steps("callee", 1);
        console.log("caller: after the callee");
        await null;
        return `${v}, caller done`;
      },
      () => {
        console.log("first run: callee");
        queueMicrotask(() => console.log("callee queued: microtask"));
      },
    ),
  );
  console.log(
    await catchPanic(
      async () => await Promise.race([steps("ra", 2), steps("rb", 1)]),
      () => {
        console.log("first run: race");
        queueMicrotask(() => console.log("race queued: microtask"));
      },
    ),
  );
  try {
    await catchPanic(async () => await throwsEarly(), () => console.log("first run: early"));
  } catch (e) {
    console.log(`caught: ${e}`);
  }
  try {
    await catchPanic(async () => await throwsLate(), () => console.log("first run: late"));
  } catch (e) {
    console.log(`caught: ${e}`);
  }
  console.log("end");
}

main();
