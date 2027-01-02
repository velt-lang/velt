const spawn = (f) => f();
const held = {};
const list = [];
let count = 0;

async function soon(what) {
  await Promise.resolve(0);
  throw new Error(what);
}

async function take(p, who) {
  try {
    console.log(who, await p);
  } catch (e) {
    console.log(who, "caught", e.message);
  }
}

async function main() {
  await spawn(async () => {
    held["p"] = soon("one");
  });
  await take(held["p"], "a record's");
  // Again, settled and handled.
  await spawn(async () => {
    await take(held["p"], "in a task");
  });

  await spawn(async () => {
    const p = soon("two");
    held["a"] = p;
    held["b"] = p;
    list.push(p, p);
  });
  delete held["a"];
  await take(held["b"], "of four holders");
  list.length = 0;

  await spawn(async () => {
    held["x"] = soon("three");
    held["y"] = soon("four");
  });
  const all = await Promise.allSettled([held["x"], held["y"]]);
  console.log(all.map((r) => r.status).join());

  // Each of many, by the task that made it and by this one.
  const tasks = [];
  for (let i = 0; i < 8; i++) {
    tasks.push(
      spawn(async () => {
        held[`k${i}`] = soon(`${i}`);
        await held[`k${i}`].catch(() => {
          count++;
          return 0;
        });
      }),
    );
  }
  await Promise.all(tasks);
  for (let i = 0; i < 8; i++) {
    await held[`k${i}`].catch(() => {
      count++;
      return 0;
    });
  }
  console.log(count);
}

await main();
