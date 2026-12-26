// Node twin of union_member_fits_made.velt: the same program with its types removed.
// The ways a program makes a union's value of the member that isn't the asserted one, each the
// only one for its union: the assertion takes the value whichever it was (#5341, #4992).

function fromAny(u) {
  return Object.keys(u).join();
}
const x = { a: "1" };
const held = x;

function inField(h) {
  return Object.values(h.v).join();
}
const h = { v: { b: "2" } };

function viewed(us) {
  return (us[0]).length;
}
const threes = [[1, "a", 2]];

function wrap (v) {
  return [v];
}
const pair = ["a", 1];

function widen(s) {
  return s;
}
const one = ["one"];

const four = [1, 2, "c", "d"];
const later = async () => four;

console.log(fromAny(held));
console.log(inField(h));
console.log(viewed(threes));
console.log((wrap (pair)[0])[0]);
console.log((widen(one)).join());
console.log(((await later())).length);
