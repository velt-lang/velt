// `(x as R)?.n` on an `any` `x`, where `R` is a record with a required named member: the member's
// type, or `undefined` when `x` is `null` or `undefined`, as in JavaScript. So does `?.["n"]`.
const none = undefined;
const nul = null;
const some = { n: 3 };
console.log((some)?.n, (none)?.n, (nul)?.n);
console.log((some)?.n ?? 7, (none)?.n ?? 7, (nul)?.n ?? 8);
console.log((some)?.["n"], (none)?.["n"]);
const o = { n: { m: "deep" }, z: null };
console.log(
  (o)?.n.m,
  (none)?.n?.m,
  (o)?.z,
  (none)?.z,
  (o)?.s,
  (nul)?.s ?? "d",
);
console.log((o)?.x, (none)?.x);
function get(v) {
  const n = (v)?.n;
  return n === undefined ? -1 : n + 1;
}
console.log(get(some), get(none), get(nul));
console.log((some)?.["n"], (none)?.["n"], (none)?.n ?? "none");
