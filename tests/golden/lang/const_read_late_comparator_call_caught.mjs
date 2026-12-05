// The Node twin of tests/golden/lang/const_read_late_comparator_call_caught.velt (the same program without its
// types).
// A comparator arrow calling a forward closure that reads a later `const`: the read before the
// `const` is set throws its `ReferenceError` to the `catch` around the sort, as in Node (#4505).
function main() {
  const f = (a, b) => a - b + k;
  try {
    console.log([3, 1, 2].sort((a, b) => f(a, b)).join(","));
  } catch (e) {
    console.log("caught " + (e).name);
  }
  const k = 0;
  console.log([3, 1, 2].sort((a, b) => f(a, b)).join(","));
}
main();
