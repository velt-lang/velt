// The Node twin of tests/golden/lang/callable_never_view.velt; its .out is what Node 22 prints.
function keyOf(r) {
  return r.__key;
}

function isRef(v) {
  return typeof v === "function" && typeof v.__key === "string";
}

const byId = (id) => id * 2;
byId.__key = "byId";
const votes = () => 3;
votes.__key = "votes";

console.log(keyOf(byId), keyOf(votes), byId(4), votes());
const held = [byId, votes];
console.log(held.map((r) => r.__key).join(","));

const view = byId;
view.__key = "viewed";
console.log(byId.__key, view.__key);
byId.__key = "byId";
console.log(view.__key, keyOf(view));

const u = votes;
console.log(isRef(u), typeof u, u === votes);
const back = u;
console.log(back(), back.__key, back === votes);
