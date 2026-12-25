// Node twin of union_member_fits_records.velt: the same program with its types removed.
// A value of a union asserted to a record its fields fit, which it isn't held as (#4992): the one
// object, so a write through the record reaches it, as in Node.

class P {
  n = 1;
}
class Q extends P {
  s = "q";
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

function keys(u) {
  return Object.keys(u).join();
}

function mixed(u) {
  const r = u;
  return Object.keys(r).join() + " " + r["b"] + " " + r["a"];
}

const c = { kind: "cfg", host: "h" };
console.log(entries(c), entries({ a: "1" }));
rename(c);
console.log(c.host);
const plain = {};
rename(plain);
console.log(Object.keys(plain).join());
console.log(keys(new Q()), keys({ z: 1 }));
const a = { a: 1 };
console.log(mixed(a), mixed({ a: 2, b: "x" }));
