
function main() {
  const m = new Map ();
  m.set("a", 1).set("b", 2).set("a", 3);
  console.log(m.size, m.get("a"), [...m.keys()]);
  const s = new Set ();
  s.add("x").add("y").add("x");
  console.log(s.size, [...s]);
  const same = m.set("c", 4) === m;
  console.log(same, s.add("z") === s);
}

main();
