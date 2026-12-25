// Node twin of union_member_fits_objects.velt: the same program with its types removed.
// A value of a union asserted to an object type or a record it isn't held as, which its fields
// fit (#5341, #4992): the one object, so a write through the assertion reaches it, as in Node.

class Both {
  n = 4;
  cry() {
    return "b" + this.n;
  }
}
class More extends Both {
  s = "m";
}
class P {
  n = 1;
}
class Q extends P {
  s = "q";
}

function bump(p) {
  p.n++;
}

function instances() {
  const b = new Both();
  const m = new More();
  const v = [b, m, { n: 7 }];
  const p = v[0];
  p.n = 9;
  p.n += 1;
  bump(v[0]);
  (v[1]).n *= 2;
  const last = v[2];
  console.log(p.n, b.n, b.cry(), m.n, last.n, p.tag);
  console.log((v[1]).n, Object.keys(v[1]).join());
}

function subclass() {
  const q = new Q();
  const v = [q, { s: "o" }];
  const h = v[0];
  h.s = "z";
  console.log(q.s, h.s, (v[1]).s, JSON.stringify(h));
}

async function later(u) {
  const p = u;
  await Promise.resolve();
  return p.n;
}

function entries(u) {
  let s = "";
  for (const [k, x] of Object.entries(u)) s += k + "=" + x + ";";
  return s;
}

function rename(u) {
  const r = u;
  r["host"] = "new";
}

function records() {
  const c = { kind: "cfg", host: "h" };
  console.log(entries(c), entries({ a: "1" }));
  rename(c);
  console.log(c.host);
  const plain = {};
  rename(plain);
  console.log(Object.keys(plain).join());
}

function keys(u) {
  return Object.keys(u).join();
}

instances();
subclass();
console.log(await later(new Both()), await later({ n: 3 }));
records();
console.log(keys(new Q()), keys({ z: 1 }));
