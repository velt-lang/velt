function part(k, next = null) {
  return { s: "s" + k, a: ["x" + k, "y" + k], next };
}
function same(x) {
  return x;
}
class Box {
  o;
  t;
  constructor(o, t) {
    this.o = o;
    this.t = t;
  }
  get inner() {
    return this.o;
  }
}
function show(p) {
  return p.s + ":" + p.a.join(",");
}
// Targets in a value a call, a cast, a literal, a constructor or a getter gives.
function byCall(p) {
  same(p).a = (p = p).a;
}
function byCast(p) {
  p.a = (p = p).a;
}
function byCastText(p) {
  p.s = (p = p).s;
}
function byLiteral(p) {
  [p][0].a = (p = p).a;
}
function byConstructor(p) {
  new Box(p, "t").o.a = (p = p).a;
}
function byGetter(p) {
  new Box(p, "t").inner.a[0] = (p = p).a[1];
}
function byDefault(m, p) {
  (m.get("none") ?? p).a = (p = p).a;
}
function byChoice(p, q, first) {
  same(p).a = (p = first ? p : q).a;
}
function byWalk(p) {
  same(p).a = (p = p.next ?? p).a;
  same(p).s += (p = p.next ?? p).s;
  return p.s;
}
async function later(x) {
  await null;
  return x;
}
async function byAwait(p) {
  same(p).a = (p = await later(p)).a;
  p.s = (p = await later(p)).s + (await later("!"));
}
// Arguments before one that assigns the variable.
function argument(x, y) {
  x.a = [...y, "z"];
}
function byArgument(p) {
  argument(p, (p = p).a);
}
function byNew(p) {
  return new Box(p, (p = p).s);
}
function byNewWalk(p) {
  return new Box(p, (p = p.next ?? p).s);
}
for (let i = 0; i < 2; i++) {
  const parts = [byCall, byCast, byCastText, byLiteral, byConstructor, byGetter, byArgument];
  for (const f of parts) {
    const p = part(1);
    f(p);
    console.log(show(p));
    f(part(2));
  }
  const w = part(9);
  await byAwait(w);
  console.log(show(w));
  await byAwait(part(10));
  const p = part(3);
  const q = part(4, p);
  byDefault(new Map(), p);
  byChoice(p, q, true);
  console.log(show(p), show(q));
  byChoice(p, q, false);
  console.log(show(p), show(q));
  console.log(byWalk(q), show(p), show(q), byWalk(part(5)));
  const b = byNew(p);
  const c = byNew(part(6));
  const d = byNewWalk(q);
  const e = byNewWalk(part(7, part(8)));
  console.log(b.t, show(b.o), c.t, show(c.o), d.t, show(d.o), e.t, show(e.o));
}
