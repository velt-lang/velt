// The Node twin of tests/golden/lang/const_read_late_sort_shapes_caught.velt (the same program without its
// types).
// A comparator that reads a `const` before its declaration throws its `ReferenceError` to the
// `catch` around the sort, whatever the comparator's shape and the array's type.

function arrowInline() {
  let s = "";
  try {
    s += [3, 1, 2].sort((a, b) => a - b + k).join(",");
  } catch (e) {
    s += "caught " + (e instanceof ReferenceError);
  }
  const k = 0;
  return s;
}

function toSortedHeld() {
  const cmp = (a, b) => a - b + k;
  let s = "";
  try {
    s += [3, 1, 2].toSorted(cmp).join(",");
  } catch (e) {
    s += "caught";
  }
  const k = 0;
  return s + " " + [3, 1, 2].toSorted(cmp).join(",");
}

function strings() {
  const cmp = (a, b) => a.length - b.length + k;
  const xs = ["ccc", "a", "bb"];
  let s = "";
  try {
    xs.sort(cmp);
    s += "sorted";
  } catch (e) {
    s += "caught " + xs.join(",");
  }
  const k = 0;
  xs.sort(cmp);
  return s + " " + xs.join(",");
}

function typedArray() {
  const cmp = (a, b) => b - a + k;
  const xs = new Float64Array([1, 3, 2]);
  let s = "";
  try {
    xs.sort(cmp);
  } catch (e) {
    s += "caught";
  }
  const k = 0;
  xs.sort(cmp);
  return s + " " + xs.join(",");
}

// The comparator also called directly in a `try` first: that call throws to its `catch` too.
function calledThenSorted() {
  const cmp = (a, b) => a - b + k;
  let s = "";
  try {
    s += cmp(1, 2);
  } catch (e) {
    s += "call caught";
  }
  try {
    s += [3, 1, 2].sort(cmp).join(",");
  } catch (e) {
    s += ", sort caught";
  }
  const k = 1;
  return s + " " + cmp(1, 2);
}

// One element: the comparator is never called, nothing throws.
function oneElement() {
  const cmp = (a, b) => a - b + k;
  const out = [7].sort(cmp).join(",");
  const k = 0;
  return out;
}

// Uncaught where it is sorted: the caller's `catch` takes it.
function sortsEarly() {
  const cmp = (a, b) => a - b + k;
  const out = [3, 1, 2].sort(cmp).join(",");
  const k = 0;
  return out;
}

console.log(arrowInline());
console.log(toSortedHeld());
console.log(strings());
console.log(typedArray());
console.log(calledThenSorted());
console.log(oneElement());
try {
  console.log(sortsEarly());
} catch (e) {
  console.log("caller caught " + (e instanceof ReferenceError));
}
