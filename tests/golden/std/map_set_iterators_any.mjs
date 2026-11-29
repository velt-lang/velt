// A `Map`'s or a `Set`'s iterator held in an `any` is iterated by `for...of` and spread there,
// as Node iterates it (#3842): through `any` both take the values the iterator has left.

function viaAny(x) {
  const out = [];
  for (const v of x) {
    out.push(`${v}`);
  }
  return out.join(",");
}

function spreadAny(x) {
  return JSON.stringify([...x]);
}

const m = new Map([
  ["a", 1],
  ["b", 2],
]);
const s = new Set([7, 8]);
console.log(viaAny(m.keys()), viaAny(m.values()), viaAny(s.values()));
console.log(spreadAny(m.values()), spreadAny(m.entries()), spreadAny(s.entries()));
const it = m.keys();
it.next();
for (const x of it) {
  console.log("held", x);
}
console.log(spreadAny(it), viaAny([3, 4]));
