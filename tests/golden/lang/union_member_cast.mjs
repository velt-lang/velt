// The Node twin of tests/golden/lang/union_member_cast.velt; its .out is what Node 22 prints.
// `u as number` (and `as boolean`) of a union holding that member, which TypeScript allows: the
// member, checked at run time as an assertion to any other member is; of a `| undefined` union,
// its present value first.
function asNumber(u) {
  return u;
}
function asFlag(u) {
  return u;
}
function maybeNumber(u) {
  return u;
}
console.log(asNumber(3) + 1, asFlag(true) ? "yes" : "no", maybeNumber(4) * 2);
