// Node twin of array_async_functions_differ.velt.
async function run(name, steps) {
  for (const s of steps) {
    for (const n of [1, 2]) {
      try {
        console.log(name, await s(n));
      } catch (e) {
        console.log(name, e instanceof RangeError, e.name, e.message);
      }
    }
  }
}
async function main() {
  const a = async (n) => {
    if (n > 1) {
      throw new Error("a");
    }
    return "a";
  };
  const b = async (n) => {
    if (n > 1) {
      throw new RangeError("b");
    }
    return "b";
  };
  const c = async (n) => {
    if (n > 1) {
      throw new TypeError("c");
    }
    return "c";
  };
  const plain = (n) => "plain " + n;
  await run("written", [a, b, plain]);
  const steps = [a, b, c, async (n) => n > 1 ? JSON.parse("{") : "d", plain];
  await run("held", steps);
  const only = [c, async (n) => "e" + n];
  for (const f of only) {
    console.log("promises", await f(1));
  }
  const nested = { steps: [b, a] };
  await run("nested", nested.steps);
}
main();
