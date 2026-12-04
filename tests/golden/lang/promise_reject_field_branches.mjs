async function say(p) {
  try {
    return "ok " + String(await p);
  } catch (e) {
    return "rej " + e.message;
  }
}

async function bad(m) {
  throw new Error(m);
}

async function badText(m) {
  throw new Error(m);
}

async function both(x) {
  return await say(x.p);
}

async function second(x) {
  return await say(x.p);
}

async function first(x) {
  return await say(x.p);
}

async function optional(x) {
  return (await say(x.p)) + " " + x.q;
}

async function pairCalls(x) {
  return [await say(x.a), await say(x.b)].join(" | ");
}

async function pairRejects(x) {
  return [await say(x.a), await say(x.b)].join(" | ");
}

async function objectType(x) {
  return [await say(x.a), await say(x.b)].join(" | ");
}

async function run(c) {
  console.log("both", await both(c ? { p: bad("d") } : { p: bad("e") }));
  console.log("second", await second(c ? { p: Promise.resolve(1) } : { p: bad("f") }));
  console.log("first", await first(c ? { p: bad("g") } : { p: Promise.resolve(1) }));
  console.log("optional", await optional(c ? { p: Promise.resolve(1), q: 1 } : { p: bad("h"), q: 2 }));
  console.log(
    "pair calls",
    await pairCalls(c ? { a: bad("x"), b: Promise.resolve(2) } : { a: Promise.resolve(1), b: bad("y") }),
  );
  console.log(
    "pair rejects",
    await pairRejects(
      c
        ? { a: Promise.reject(new Error("ra")), b: Promise.resolve("s") }
        : { a: Promise.resolve(1), b: Promise.reject(new Error("rb")) },
    ),
  );
  console.log(
    "object type",
    await objectType(
      c
        ? { a: Promise.reject(new Error("oa")), b: Promise.resolve("s") }
        : { a: Promise.resolve(1), b: badText("ob") },
    ),
  );
}

async function main() {
  await run(true);
  await run(false);
}

main();
