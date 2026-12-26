// An async generator held as `any` and read through a cast: a `for await` left early and `return()`
// close it, its cleanup awaited, though the `any` still holds it (#5864).
// Node twin: any_as_async_generator_closed.mjs.
// check: no leaks
async function* gen(at, fail) {
  try {
    yield 1;
    if (fail) {
      throw new Error("x");
    }
    yield 2;
    yield 3;
  } finally {
    await null;
    console.log(at, "closed");
  }
}

async function step(held) {
  console.log((await (held).next()).value);
}

async function main() {
  const held = gen("break", false);
  for await (const v of held) {
    console.log(v);
    break;
  }
  console.log("after break", (await held.next()).done);

  const called = gen("call", false);
  const typed = called;
  console.log((await typed.next()).value);
  console.log((await typed.return()).done);
  console.log("after call", (await called.next()).done);

  const shared = gen("shared", false);
  await step(shared);
  await step(shared);
  console.log("shared goes on");
  for await (const v of shared) {
    console.log(v);
  }

  const unread = gen("unread", false);
  await (unread).return();
  console.log("after unread", (await unread.next()).done);

  const failing = gen("throw", true);
  try {
    for await (const v of failing) {
      console.log(v);
    }
  } catch (e) {
    console.log("caught", (e).message);
  }
}

main();
