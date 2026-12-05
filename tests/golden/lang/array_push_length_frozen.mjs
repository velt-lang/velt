// The Node twin of tests/golden/lang/array_push_length_frozen.velt (the same program without its types).
function main() {
  const frozen = [1];
  Object.freeze(frozen);
  const xs = [4];
  console.log(xs.unshift(3) / 4, xs.push(3) / 2, xs.push(1, 2) / 2, xs.push() / 2);
  const n = xs.push(3);
  const at         = xs.push(3);
  console.log(n / 4, at, typeof n, xs);
  xs.push(9);
  xs.unshift(8, 7);
  try {
    console.log(frozen.push(2));
  } catch (e) {
    console.log(String(e), frozen);
  }
  try {
    console.log(frozen.unshift(2) + 1);
  } catch (e) {
    console.log(String(e), frozen);
  }
  console.log(xs, frozen);
}
main();
