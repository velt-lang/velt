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
  const ks = [{ k: "a", n: 1 }];
  asK(ks[0]).n++;
  const kn = [{ k: "a", n: 1 }, null];
  const r = asKOrNull(kn[0]);
  if (r) r.n++;
  const r2 = asKOrNothing(kn[0]);
  if (r2) r2.n++;
  console.log(ks[0].n, kn[0].n, asKOrNull(kn[1]), asKOrNothing(kn[1]));
}

function asKMaybe(u) {
  return u;
}
function asCD(u) {
  return u;
}
function asText(x) {
  return x;
}

function nothings() {
  const ks = [{ k: "a", n: 5 }];
  const r = asKMaybe(ks[0]);
  if (r) r.n++;
  console.log(ks[0].n, asText("s"), asText(null), asText(undefined));
  const cs = [{ c: 1 }];
  const cd = asCD(cs[0]);
  if (cd && "c" in cd) cd.c++;
  console.log(cs[0].c, asCD({ d: "x" }));
}

function through(u) {
  return u;
}

function noCast() {
  const k = { tag: "n", m: 1 };
  const r = through(k);
  if (typeof r !== "string") r.m++;
  const q = through(k);
  if (typeof q !== "string") q.m += 10;
  console.log(k.m);
}

function bumpE(o) {
  o.e += 10;
}

function passed() {
  const p = [{ e: 1 }, "x"];
  p[0].e = 8;
  bumpE(p[0]);
  console.log(p[0].e);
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
nothings();
noCast();
passed();
later([{ a: 0 }]).then((n) => console.log("async", n));
