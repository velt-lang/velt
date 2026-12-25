class Net extends Error {}
class Io extends Error {}
const show = async (run) => {
  try {
    console.log(await run());
  } catch (e) {
    console.log("rejected", e.message);
  }
};
class Plain {
  get(n) {
    return Promise.resolve(n);
  }
}
class More extends Plain {
  get(n) {
    return super.get(n).then((v) => v + 1);
  }
}
class Remote {
  async get(n) {
    if (n > 1) throw new Net("remote");
    return n;
  }
}
const sources = [new Plain(), new More(), new Remote()];
for (const s of sources) {
  await show(() => s.get(1));
  await show(() => s.get(2));
}
class Memory {
  async text(key) {
    return "memory " + key;
  }
  async record(key) {
    await null;
    return {
      key,
      list: ["one", "two"],
    };
  }
  async close() {
    console.log("closed");
  }
}
class Logged extends Memory {
  async text(key) {
    if (key === "none") throw new Io("no " + key);
    return "logged " + (await super.text(key));
  }
  async record(key) {
    const r = await super.record(key);
    r.list.push("logged");
    return r;
  }
  async close() {
    await super.close();
    console.log("closed the log");
  }
}
class Failing {
  async text(key) {
    throw new Net("text " + key);
  }
  async record(key, n) {
    throw new RangeError(`record ${key} ${n}`);
  }
  async close() {
    throw new Net("close");
  }
}
const stores = [new Memory(), new Logged(), new Failing()];
for (const s of stores) {
  await show(() => s.text("a"));
  await show(() => s.text("none"));
  await show(() => s.record("r", 3));
  await show(async () => {
    await s.close();
    return "done";
  });
}
const memories = [new Memory(), new Logged()];
for (const m of memories) await show(() => m.text("none"));
const textOf = async (s) => await s.text("generic");
await show(() => textOf(new Logged()));
await show(() => textOf(new Failing()));
const made = sources.map((s, i) => s.get(i));
console.log("made", made.length);
made.forEach((p, i) => {
  p.then(
    (v) => console.log("then", i, v),
    (e) => console.log("failed", i, e.message),
  );
});
Promise.resolve()
  .then(() => console.log("step 1"))
  .then(() => console.log("step 2"))
  .then(() => console.log("step 3"))
  .then(() => console.log("step 4"));
console.log((await Promise.allSettled(made)).map((r) => r.status));
await show(() => Promise.all(stores.slice(0, 2).map((s) => s.text("all"))));
