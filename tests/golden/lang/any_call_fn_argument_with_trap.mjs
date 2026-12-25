// Node twin of any_call_fn_argument_with_trap.velt.
const p = new Proxy({}, {
  get: (o, k) => {
    if (k === "bad") {
      throw new RangeError("trap");
    }
    return 1;
  }
});
function go(f) {
  return f();
}
class Host {
  name = "host";
  load(key, fetcher) {
    return { key, done: fetcher(this.name + key) };
  }
  each(xs, f) {
    xs.forEach((x, i) => f(x, i));
    return xs.length;
  }
  map(f) {
    try {
      return f(4);
    } catch (e) {
      return `map caught ${e.message}`;
    }
  }
}
function hooks(o) {
  return o.start().then(async (s) => s + (o.end ? await o.end(2) : "-"));
}
async function main() {
  console.log(p.x);
  console.log(await go(async () => 5));
  console.log(await go(() => Promise.resolve(p.y + 1)));
  try {
    await go(async () => {
      throw new TypeError("own");
    });
  } catch (e) {
    console.log(e.name, e.message);
  }
  try {
    await go(async () => p.bad);
  } catch (e) {
    console.log(e.name, e.message);
  }
  const host = new Host();
  const r = host.load("k", async (k) => k + p.z);
  console.log(r.key, await r.done);
  console.log(await host.load("q", (k) => Promise.reject(new Error("no " + k))).done.catch((e) => e.message));
  let sum = 0;
  console.log(host.each([1, 2, 3], (x, i) => {
    sum += x * i;
  }), sum);
  try {
    host.each([1, 2], (x) => {
      if (x === 2) {
        throw new Error("at " + x);
      }
    });
  } catch (e) {
    console.log("each", e.message);
  }
  console.log(host.map((n) => "n" + n));
  console.log(host.map(() => {
    throw new Error("f");
  }));
  const run = hooks;
  console.log(await run({ start: async () => "s", end: async (n) => n * 2 }));
  console.log(await run({ start: async () => "s" }));
}
main();
