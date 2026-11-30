// Node twin of map_set_iterator_positions.velt.
// The position an iterator helper's callback gets is a `number`, as in Node (#3842): `i / 2` is
// a fraction, and a callback may declare `i: number`; in a loop the compiler fuses and in a helper
// kept as a value alike.
function main() {
  const m = new Map([
    ["a", 1],
    ["b", 2],
    ["c", 3],
  ]);
  for (const v of m.values().map((x, i) => i / 2)) {
    console.log("fused map", v);
  }
  for (const v of m.values().filter((x, i) => i / 2 == 0.5)) {
    console.log("fused filter", v);
  }
  for (const v of m.values().map((x, i) => x + i / 2).filter((y, j) => j / 2 != 0.5)) {
    console.log("fused chain", v);
  }
  const halves = m.values().map((x, i) => i / 2);
  console.log("stored map", [...halves].join(","));
  console.log("stored filter", [...m.values().filter((x, i) => i / 2 == 1)].join(","));
  m.values().forEach((x, i) => {
    console.log("forEach", i / 2);
  });
  console.log("some", m.values().some((x, i) => i / 2 == 0.5));
  console.log("every", m.values().every((x, i) => i / 2 < 1.5));
  console.log("find", m.values().find((x, i) => i * 0.5 == 1));
  console.log("reduce", m.values().reduce((acc, x, i) => acc + i / 2, 0));
  console.log("reduce first", m.values().reduce((acc, x, i) => acc + i / 2));
  console.log("flatMap", [...m.keys().flatMap((k, i) => [k, i / 2])].join(","));
  console.log("typed map", [...m.values().map((x, i) => x + i)].join(","));
  console.log("typed filter", [...m.keys().filter((k, i) => i != 1)].join(","));
  for (const v of m.values().map((x, i) => x * i)) {
    console.log("typed fused", v);
  }
}

main();
