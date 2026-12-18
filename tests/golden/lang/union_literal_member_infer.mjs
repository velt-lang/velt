// Node twin of union_literal_member_infer.velt.
function count(xs, t) {
  return `${xs.length} ${typeof t}`;
}
console.log(count([false], 1));
console.log(count([false, false], "a"));
console.log(count([false, 2], 1));
console.log(count([3, false], 1));

function present(xs) {
  const out = [];
  for (const x of xs) {
    if (x !== "none") {
      out.push(x);
    }
  }
  return out;
}
console.log(present(["none", 4, 5]));
console.log(present([true, "none"]));
console.log(present(["none", true]));
console.log(present(["none"]).length);

function zeros(xs, t) {
  return xs.length;
}
console.log(zeros([0], "a"));

function two(xs) {
  return xs.length;
}
console.log(two(["a"]), two(["a", "b"]));

function firstOr(xs) {
  return xs.length > 0 ? xs[0] : 0;
}
console.log(firstOr([0]));

async function settled(p, t) {
  const v = await p;
  return `${v} ${typeof t}`;
}
console.log(await settled(Promise.resolve(7), 1));
