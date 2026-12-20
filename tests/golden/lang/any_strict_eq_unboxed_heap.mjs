// Node twin of any_strict_eq_unboxed_heap.velt.
const Comment = Symbol("Comment");

function main() {
  const xs = [true, false, null, "abc", Comment, 1];
  let hits = 0;
  for (let i = 0; i < 2000; i++) {
    const x = xs[i % 6];
    if (x === true) hits++;
    if (false === x) hits++;
    if (x === null) hits++;
    if (x === "abc") hits++;
    if (x === Comment) hits++;
  }
  console.log(hits);
}
main();
