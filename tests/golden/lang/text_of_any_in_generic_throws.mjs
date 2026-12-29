// `String(x)` of a type parameter's `x`, called for an `any`: what its `toString` throws is caught
// where it is written.
function writeText(x) {
  try {
    console.log(String(x));
  } catch (e) {
    console.log("caught", e.message);
  }
}
writeText({
  toString() {
    throw new Error("raised");
  },
});
writeText({
  toString() {
    return "its own text";
  },
});
