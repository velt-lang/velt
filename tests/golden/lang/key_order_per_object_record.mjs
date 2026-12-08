// Node twin of key_order_per_object_record.velt.
function part(o, ks) {
  const r = {};
  for (const k of ks) r[k] = o[k];
  return r;
}

function pick(o, ks) {
  const r = {};
  for (const k of ks) r[k] = o[k];
  return r;
}

function main() {
  const x = { b: "1", a: 1 };
  const y = { a: 2, b: "2", c: true };
  const k2 = { b: "6", a: 6 };
  const k3 = { a: 7, b: "7" };
  const k = pick(y, ["a", "b"]);
  console.log(k, Object.keys(k).join(","), JSON.stringify(k));
  const kb = pick(x, ["b"]);
  console.log(kb, Object.keys(kb).join(","));
  console.log(k2, k3, JSON.stringify([k2, k3, k]));
  const p2 = { b: "4", a: 4 };
  const p3 = { a: 5, c: false };
  const p = part(y, ["b", "a"]);
  console.log(p, Object.keys(p).join(","), JSON.stringify(p));
  const pc = part(y, ["a", "c"]);
  console.log(pc, Object.keys(pc).join(","), JSON.stringify(pc));
  console.log(p2, p3, Object.keys(p2).join(","), Object.keys(p3).join(","));
}
main();
