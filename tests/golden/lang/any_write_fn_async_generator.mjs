// The Node twin of tests/golden/lang/any_write_fn_async_generator.velt (the same program without its types).
async function main() {
  const h = {
    each: async function*() {}
  };
  const a = h;
  a.each = async function*() {
    yield 1;
    await null;
    throw new Error("each");
  };
  try {
    for await (const v of h.each())console.log(v);
  } catch (e) {
    console.log("caught " + String(e));
  }
  a.maybe = async function*(s) {
    try {
      yield s + 1;
      yield s + 2;
    } finally{
      console.log("closed");
    }
  };
  for await (const v of h.maybe("s")){
    console.log(v);
    break;
  }
}
main();
