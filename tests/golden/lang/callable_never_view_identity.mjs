// The Node twin of tests/golden/lang/callable_never_view_identity.velt; its .out is what Node 22
// prints.
function same(a, b) {
  return a === b;
}

function fail() {
  throw new Error("boom");
}

const byId = (id) => id * 2;
byId.__key = "byId";
const votes = () => 3;
votes.__key = "votes";

const v = byId;
const other = byId;
const w = votes;
console.log(same(byId, byId), same(v, byId), v === other, v === w);
console.log([v, w].indexOf(other), [v].indexOf(w));
const m = new Map();
m.set("byId", v);
m.set("again", byId);
m.set("votes", votes);
console.log(m.get("byId") === m.get("again"), m.get("byId") === m.get("votes"));

const s = (x) => "got " + x;
s.tag = "sink";
console.log(s.tag);
try {
  console.log(s(fail()));
} catch (e) {
  console.log("caught", e.message);
}
