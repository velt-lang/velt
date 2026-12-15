function keys(u) {
  const r = u;
  return Object.keys(r).join(",") + " " + r["s"];
}

function main() {
  const other = { t: "z", s: "q" };
  const a = other;
  console.log(keys(a));
  const ex = { t: "x", s: "r" };
  const b = ex;
  console.log(b.t, b.s);
  const plain = { k: "v", s: "w" };
  const c = plain;
  console.log(keys(c));
  const held = { v: { t: "z", s: "n" }, w: { t: "x", s: "m" } };
  const h = held;
  console.log(keys(h.v), h.w.s);
}

main();
