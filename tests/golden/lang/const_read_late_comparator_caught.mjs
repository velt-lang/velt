// The Node twin of tests/golden/lang/const_read_late_comparator_caught.velt (the same program without its
// types).
// A forward closure reading a later `const`, given to `sort` as its comparator: the read before
// the `const` is set throws its `ReferenceError` to the `catch` around the sort, as in Node, and
// the sort after the `const` sorts (#4505).
function main() {
  const cmp = (a, b) => a - b + k;
  try {
    console.log([3, 1, 2].sort(cmp).join(","));
  } catch (e) {
    console.log("caught " + (e).name);
  }
  const k = 0;
  console.log([3, 1, 2].sort(cmp).join(","));
}
main();
