class C {
  n = 1;
}
class E {
  k = 2;
}
function asUnknown(x) {
  const y = x;
  const u = y;
  return u;
}
function chosen(x) {
  const y = x;
  const u = Math.random() < 2 ? y : null;
  return u === null;
}
function anded(x) {
  const y = x;
  const u = Math.random() < 2 && y;
  return u === null;
}
function narrowed(x) {
  const y = x;
  if (typeof y == "object") {
    const u = y;
    return u === null ? "null" : "object";
  }
  return "other";
}
function twice(x) {
  const y = x;
  const u = y;
  const w = y;
  return u === w;
}
function kept(x) {
  const y = x;
  const m = new Map();
  m.set("a", y);
  let last = 1;
  last = y;
  return m.size + [y].length + (last === null ? 10 : 0);
}
const none = null;
const noA = null;
for (const c of [none, new C(), none]) {
  const u = asUnknown(c);
  console.log(u === null, chosen(c), narrowed(c), twice(c), kept(c));
}
console.log(
  anded(noA),
  anded({
    n: 1,
  }),
  anded("s"),
  anded(noA),
);
