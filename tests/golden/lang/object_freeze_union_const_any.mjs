// The Node twin of tests/golden/lang/object_freeze_union_const_any.velt; its .out is what Node 22
// prints.
export const X = (() => {
  const a = { kind: "a", n: 1 };
  Object.freeze(a);
  return a;
})();
export const Y = (() => {
  const a = { kind: "a", n: 1 };
  Object.freeze(a);
  return a;
})();

function poke(o, n) {
  try {
    o.n = n;
    console.log("wrote", n);
  } catch (e) {
    console.log("threw", n, e instanceof TypeError);
  }
}

poke(X, 1);
poke(X, 2);
poke(Y, 3);
poke(Y, 4);
console.log(X.n, Y.n, X.kind);
