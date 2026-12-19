// A sync-or-async callback's result (`string | Promise<string>`) from an async function passed as
// the callback: kept as a value, its promise runs up to its first wait at once, as in JavaScript;
// awaited right away, in the same order as `await` of the async function's own call.


async function work(tag) {
  console.log(`start ${tag}`);
  await null;
  console.log(`end ${tag}`);
  return tag;
}

function plain(tag) {
  console.log(`plain ${tag}`);
  return tag;
}

function keep(f, tag) {
  const r = f(tag);
  console.log(`kept ${tag}`);
  return r;
}

async function awaitNow(f, tag) {
  const v = await f(tag);
  console.log(`awaited ${tag}`);
  return v;
}

async function main() {
  const kept = keep(work, "a");
  console.log("after keep");
  console.log(`got ${await kept}`);

  const both = [keep(work, "b"), keep(plain, "c"), keep(work, "d")];
  console.log("after the array");
  for (const r of both) {
    console.log(`got ${await r}`);
  }

  const first = awaitNow(work, "e");
  const second = awaitNow(work, "f");
  console.log("both started");
  console.log(`${await first} ${await second}`);

  console.log(await awaitNow(plain, "g"));
  const tick = Promise.resolve().then(() => console.log("tick"));
  console.log(await awaitNow(work, "h"));
  await tick;
}

await main();
