function both(a, b) {
  return a;
}
function main() {
  const o = { n: 1 };
  const r = o;
  r.n = 2;
  console.log(o.n);
  const s = { ...r, tag: "x" };
  console.log(s.n, s.tag, r.tag, Object.keys(s).join(","));
  const full = { n: 5, tag: "a" };
  const rf = full;
  const sf = { ...rf, n: 6 };
  console.log(sf.n, sf.tag, Object.keys(sf).join(","));
  const g = both(o, {});
  const sg = { ...g, tag: "y" };
  console.log(sg.n, sg.tag, g.tag);
  const w = { t: o };
  const sw = { ...w.t, tag: "z" };
  console.log(sw.n, sw.tag, Object.keys(sw).join(","));
  const d = { k: 3 };
  console.log(d.k);
}
main();
