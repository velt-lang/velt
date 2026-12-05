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
  console.log(p.id, p.name, q.id, q.name, lit.id, lit.name);
  console.log(Object.keys(p).sort().join(","), Object.keys(q).sort().join(","));
  const y = { a: 2, b: "2", c: true };
  const rl = { b: "x", a: 1 };
  const ab = part(y, ["a", "b"]);
  const ba = part(y, ["b", "a"]);
  const abc = part(y, ["a", "b", "c"]);
  const none = part(y, []);
  for (const x of [ab, ba, abc, none, rl]) {
    console.log(x.a, x.b, x.c, Object.keys(x).sort().join(","));
  }
  const parsed = JSON.parse('{"name":"a","id":1}');
  console.log(lit, parsed, JSON.stringify(parsed));
  const rs = JSON.parse('[{"b":"y","a":2},{"b":"z","a":3,"c":true}]');
  console.log(rs, JSON.stringify(rs));
}
main();
