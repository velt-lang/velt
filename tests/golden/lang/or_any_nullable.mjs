// `string | undefined`, a nullable number, an enum and a union of primitives on the left of an `any`
// (#5458): the `any` as it is. Its Node twin is the `.mjs`.
function f(a, n, v) {
  const x = a || v.x;
  const y = n ?? v.x;
  console.log(x, y, x + 1, y + 1, typeof x, typeof y, a ?? v.x);
}

f(undefined, null, { x: 5 });
f("", 0, { x: { k: 1 } });
f("s", 2, {});
f(undefined, null, {});

function g(e, u, v) {
  console.log(e || v.x, u || v.x, (u || v.x) + 1);
}

g(0, "", { x: true });
g(1, 2, { x: true });
