// Node twin of module_async_callback_throws.velt.
function make(name, load) {
  return { load, name };
}
const direct = async (n) => {
  if (n > 1) {
    throw new RangeError("direct " + n);
  }
  return "v" + n;
};
const later = async (n) => {
  await Promise.resolve();
  if (n > 1) {
    throw new Error("later " + n);
  }
  return "w" + n;
};
const field = { load: async (n) => n > 1 ? fail(n) : "x" + n, name: "field" };
const made = make("made", async (n) => {
  const read = await direct(n);
  return "made " + read;
});
const plain = make("plain", (n) => {
  if (n > 1) {
    throw new TypeError("plain " + n);
  }
  return "y" + n;
});
const loads = [direct, async (n) => n > 1 ? fail(n + 10) : "z"];
const setup = async (get) => {
  const g = get();
  return () => "view " + g;
};
function fail(n) {
  throw new Error("fail " + n);
}
async function run(name, load) {
  for (const n of [1, 2]) {
    try {
      console.log(name, await load(n));
    } catch (e) {
      console.log(name, e instanceof RangeError, e.name, e.message);
    }
  }
}
async function main() {
  await run("direct", direct);
  await run("later", later);
  await run(field.name, field.load);
  await run(made.name, made.load);
  await run(plain.name, plain.load);
  for (const l of loads) {
    await run("loads", l);
  }
  const view = await setup(() => 3);
  console.log(view());
  try {
    await setup(() => {
      throw new Error("no props");
    });
  } catch (e) {
    console.log(e.message);
  }
}
main();
