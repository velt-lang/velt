// An async generator held as `any` cast to `AsyncGenerator<T>` rejects with what its body throws, in
// `for await`, `next()`, `yield*`, as a parameter, a result and in an object type (#5864).
// Node twin: any_as_async_generator.mjs.
// check: no leaks
async function* gen(fail) {
  yield 1;
  if (fail) throw new Error("x");
  yield 2;
}
async function read(at, h) {
  try {
    for await (const v of h) console.log(at, v);
  } catch (e) {
    console.log(at, "caught", (e).message);
  }
}
async function* outer(inner) {
  yield 0;
  yield* inner;
  yield 9;
}
function result(x) {
  return x;
}
                                                                                 

async function main() {
  const held = gen(true);
  try {
    for await (const v of held) console.log("loop", v);
  } catch (e) {
    console.log("loop caught", (e).message);
  }
  const stepped = (gen(true));
  console.log((await stepped.next()).value);
  try {
    await stepped.next();
  } catch (e) {
    console.log("next caught", (e).message);
  }
  console.log((await stepped.next()).done);
  await read("delegate", outer(gen(true)));
  await read("delegate", outer(gen(false)));
  const arg = gen(true);
  await read("argument", arg);
  await read("result", result(gen(true)));
  const object = { items: gen(true), start: () => gen(true) };
  const source = object;
  await read("field", source.items);
  await read("method", source.start());
}
main();
