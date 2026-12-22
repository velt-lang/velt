// The Node twin of tests/golden/lang/any_write_fn_sync_generator.velt (the same program without its types).
function main() {
  const h = {
    each: function*() {}
  };
  const a = h;
  a.each = function*() {
    yield 1;
    throw new Error("each");
  };
  try {
    for (const v of h.each())console.log(v);
  } catch (e) {
    console.log("caught " + String(e));
  }
}
main();
