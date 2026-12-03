// The Node twin of tests/golden/lang/promise_union_cast_never.velt; its .out is what Node 22 prints.
async function main() {
  const e = new Error("x");
  const xs = [Promise.reject(e), 1];
  try {
    await (xs[0]);
  } catch (err) {
    console.log("a", (err).message);
  }
  const ys = [1, Promise.reject(new Error("y")), Promise.reject(new Error("z"))];
  for (const y of ys) {
    if (typeof y == "number") {
      console.log("n", y);
      continue;
    }
    try {
      await (y);
    } catch (err) {
      console.log("c", (err).message);
    }
  }
  const zs = [Promise.resolve(2), 3];
  console.log("r", await (zs[0]));
  const q = Promise.reject(e);
  q.catch(() => {});
  console.log(typeof xs[1]);
}

main();
