// Node twin of any_call_none_sort.velt: the same program with its types removed.
class Neg extends Error {}
function check(x) {
  if (x < 0) {
    throw new Neg("neg");
  }
  return x;
}
function id(x) {
  return x * 2;
}
function main() {
  const f = check;
  console.log(typeof f);
  const arr = [3, 1, 2];
  arr.sort((a, b) => id(a) - id(b));
  console.log(arr.join(","));
  const t = arr.toSorted((a, b) => id(b) - id(a));
  console.log(t.join(","));
  const nums = [5, 4, 6];
  nums.sort((a, b) => id(a) - id(b));
  console.log(nums.join(","));
  try {
    console.log(check(-1));
  } catch (e) {
    console.log("caught", e instanceof Neg);
  }
}
main();
