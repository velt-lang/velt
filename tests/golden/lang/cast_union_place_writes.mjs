// Node twin of cast_union_place_writes.velt: the same program with its types removed.

function bump(o) {
  o.a += 10;
}

function elements() {
  const p = [{ a: 1 }, "x"];
  p[0].a = 8;
  console.log(p[0].a);
  bump(p[0]);
  console.log(p[0].a);
  p[0].a += 5;
  p[0].a++;
  p[0].a--;
  console.log(p[0].a);
  let i = 0;
  p[i].a *= 2;
  console.log(p[0].a);
}

function three() {
  const q = ["s", { b: "x" }, { a: 2 }];
  q[2].a = 20;
  q[1].b = "y";
  console.log(q[2].a, q[1].b);
}

function param(u) {
  u.a = 30;
  bump(u);
  console.log(u.a);
}

function fields() {
  const holder = { v: { a: 4 } };
  holder.v.a = 40;
  bump(holder.v);
  console.log(holder.v.a);
  const u = { a: 3 };
  param(u);
  console.log(u.a);
}

function asK(u) {
  return u;
}
function asKOrNull(u) {
  return u;
}
function asKOrNothing(u) {
  return u;
}

function returned() {
  const k = { k: "a", n: 1 };
  asK(k).n++;
  const r = asKOrNull(k);
  if (r) r.n++;
  const r2 = asKOrNothing(k);
  if (r2) r2.n++;
  console.log(k.n, asKOrNull(null), asKOrNothing(null));
}

function through(u) {
  return u;
}

function noCast() {
  const k = { k: "a", n: 1 };
  const r = through(k);
  if (typeof r !== "string") r.n++;
  const q = through(k);
  q.n += 10;
  console.log(k.n);
}

async function later(p) {
  p[0].a = 70;
  bump(p[0]);
  return p[0].a;
}

elements();
three();
fields();
returned();
noCast();
later([{ a: 0 }]).then((n) => console.log("async", n));
