// The cast of an async generator from `any` in a program that does nothing else through `any` and
// has no `try` (#5864).
// Node twin: any_as_async_generator_alone.mjs.
// check: no leaks
async function* gen(fail) {
  yield "a";
  if (fail) throw new Error("x");
  yield "b";
}
async function main() {
  const held = gen(false);
  const typed = held;
  for await (const v of typed) console.log(v);
}
main();
