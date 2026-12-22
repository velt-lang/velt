// The Node twin of tests/golden/lang/any_write_fn_generator.velt (the same program without its types).
async function main() {
  const h = {
    sync: null
  };
  const a = h;
  a.sync = function*() {
    try {
      yield 1;
      yield 2;
      throw new Error("gen");
    } finally{
      console.log("closed");
    }
  };
  try {
    for (const v of h.sync())console.log(v);
  } catch (e) {
    console.log("caught " + e);
  }
  for (const v of h.sync()){
    console.log("first " + v);
    break;
  }
  a.asynchronous = async function*(n) {
    yield n;
    throw new Error("agen");
  };
  try {
    for await (const v of h.asynchronous(7))console.log(v);
  } catch (e) {
    console.log("caught " + e);
  }
  a.sync = function*() {
    yield 5;
  };
  console.log([
    ...h.sync()
  ].join());
}
main();
