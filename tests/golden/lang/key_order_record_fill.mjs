// Node twin of key_order_record_fill.velt.
function pick(o, ks) {
  const r = {};
  for (const k of ks) r[k] = o[k];
  return r;
}

function part(o, ks) {
  const r = {};
  for (const k of ks) r[k] = o[k];
  return r;
}

function main() {
  const u = { id: 1, name: "n", email: "e" };
  const lit = { name: "m", id: 2 };
  const p = pick(u, ["id", "name"]);
  const q = pick(u, ["name", "id"]);
  console.log(p, q, lit);
  console.log(Object.keys(p).join(","), Object.keys(q).join(","), JSON.stringify([p, q, lit]));
  const y = { a: 2, b: "2", c: true };
  const rl = { b: "x", a: 1 };
  const ab = part(y, ["a", "b"]);
  const ba = part(y, ["b", "a"]);
  const ca = part(y, ["c", "a"]);
  const none = part(y, []);
  console.log(ab, ba, ca, none, rl);
  for (const x of [ab, ba, ca, none, rl]) {
    console.log(Object.keys(x).join(","), JSON.stringify(x));
  }
  ba.c = false;
  console.log(ba, Object.keys(ba).join(","));
}
main();
