// The Node twin of tests/golden/std/json_replacer_this_nested.velt (the same program without its
// types).
const o = { a: { b: 1 }, list: [1, { c: 2 }] };
try {
  console.log(
    JSON.stringify(o, function (k, v) {
      if (k === "b" || k === "0" || k === "c" || k === "a") {
        console.log(k, JSON.stringify(this));
      }
      return v;
    }),
  );
} catch (e) {
  console.log("caught", e.name);
}

const swapped = JSON.stringify({ inner: { n: 1 } }, function (k, v) {
  if (k === "inner") {
    return { swapped: true, n: 5 };
  }
  if (k === "n") {
    console.log("holder of n:", JSON.stringify(this));
  }
  return v;
});
console.log(swapped);

console.log("end");
