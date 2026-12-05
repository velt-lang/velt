// The Node twin of tests/golden/lang/concat_generic_call_operand.velt (the same program without its
// types).
// A generic call as an operand of a string `+` (`"s" + xs.reduce(f, 0)`): the call's type
// parameters come from its arguments, as in TypeScript; the string only types a call that has
// nothing else (concat_generic_call_string_typed) (#4506).
function first(xs) {
  return xs[0];
}

function main() {
  const add = (x, y) => x + y;
  console.log("ran" + [1, 2].reduce(add, 0));
  console.log([1, 2].reduce(add, 0) + "!");
  const s = "sum " + [1, 2, 3].reduce(add, 0);
  console.log(s);
  const t = [1, 2, 3].reduce(add, 10) + " total";
  console.log(t);
  let u = "u";
  u += [4, 5].reduce(add, 0);
  console.log(u);
  console.log("first " + first([7, 8]) + " " + first(["a", "b"]));
  console.log("joined " + [1, 2].reduce((acc, x) => acc + x, ""));
  const n = 1 + [1, 2].reduce(add, 0);
  console.log(n);
}
main();
