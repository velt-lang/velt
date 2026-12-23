// `then`, `catch` and `finally` with a callback that gives a promise or not: its promise is adopted,
// another value is the result as it is, each with the microtasks of Node (#5498). Its Node twin
// is the `.mjs`.
const log = [];
const opt = (k) =>
  k === 0 ? undefined : k === 1 ? Promise.resolve("p") : Promise.reject(new Error("no"));
const val = (k) => (k === 1 ? Promise.resolve(8) : 7);
const show = (r) => (r instanceof Promise ? "promise" : String(r));

async function beside(name, f) {
  log.length = 0;
  const run = async () => {
    try {
      await f();
    } catch (e) {
      log.push("caught " + (e).message);
    }
  };
  const count = async () => {
    for (let i = 0; i < 9; i++) {
      await null;
      log.push(String(i));
    }
  };
  await Promise.all([run(), count()]);
  console.log(name, log.join(","));
}

const bad = () => Promise.reject(new Error("first"));
const nothing = async () => {};

async function main() {
  for (let k = 0; k < 3; k++) {
    console.log("-", k);
    await beside("then", async () => {
      log.push(show(await Promise.resolve(3).then((x) => (x === 3 ? opt(k) : undefined))));
    });
    await beside("then value", async () => {
      log.push(show(await Promise.resolve(3).then(() => val(k))));
    });
    await beside("then named", async () => {
      log.push(show(await Promise.resolve(k).then(opt)));
    });
    await beside("then rejected", async () => {
      log.push(show(await bad().then(() => opt(k))));
    });
    await beside("then void", async () => {
      log.push(show(await nothing().then(() => opt(k))));
    });
    await beside("then both", async () => {
      log.push(show(await bad().then(() => opt(1), (e) => opt(k))));
      log.push(show(await Promise.resolve(1).then(() => opt(k), () => opt(1))));
    });
    await beside("catch", async () => {
      log.push(show(await bad().catch(() => opt(k))));
      log.push(show(await Promise.resolve(4).catch(() => opt(k))));
    });
    await beside("finally", async () => {
      log.push(show(await Promise.resolve(5).finally(() => opt(k))));
    });
    await beside("throws", async () => {
      log.push(
        show(
          await Promise.resolve(5).then((x) => {
            if (k === 0) {
              throw new Error("thrown");
            }
            return opt(k);
          }),
        ),
      );
    });
    await beside("chain", async () => {
      log.push(
        show(
          await Promise.resolve(1)
            .then(() => opt(k))
            .then((s) => s ?? "none")
            .catch((e) => "c " + (e).message),
        ),
      );
    });
  }
}

main();
