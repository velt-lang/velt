// A `let` without a type, holding a promise or nothing (`let p = cache.get(k)`), takes what the
// promises assigned to it later reject with, as a `Promise<T> | undefined` written there would;
// one that rejects already keeps that too. Stored into a `Map`'s `Promise<T>` from there, they
// reach its site (sigx's request cache in `render-core.ts`).
class AErr extends Error {}
class BErr extends Error {}

async function failA() {
  throw new AErr("a");
}

function load(ctx, key, fetcher) {
  let promise = ctx.cache.get(key);
  if (!promise) {
    promise = fetcher();
    ctx.cache.set(key, promise);
  }
  return promise;
}

async function show(p) {
  try {
    console.log("ok", await p);
  } catch (e) {
    console.log("caught", e.message, e instanceof AErr, e instanceof BErr);
  }
}

function flag() {
  return false;
}

async function main() {
  const ctx = { cache: new Map(), maybe: null };
  await show(load(ctx, "one", async () => 1));
  await show(load(ctx, "one", async () => 2));
  ctx.cache.set("a", failA());
  await show(load(ctx, "a", async () => 3));
  await show(load(ctx, "b", async () => {
    throw new BErr("b");
  }));
  let m = ctx.maybe;
  if (m === null) {
    m = (async () => {
      throw new BErr("m");
    })();
    ctx.maybe = m;
  }
  await show(ctx.maybe);
  let c = flag() ? undefined : Promise.resolve(4);
  await show(c);
  c = (async () => {
    throw new AErr("c");
  })();
  await show(c);
}

main();
