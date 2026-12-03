// Node twin of map_set_iterator_positions.velt.
// The position an iterator helper's callback gets is a `number`, as in Node (#3842): `i / 2` is
// a fraction, and a callback may declare `i: number`; in a loop the compiler fuses and in a helper
// kept as a value alike.
function restNamed(...a) {
  return a.length * 10 + a[a.length - 1];
}

const restArrow = (...a) => a[a.length - 1] != 1;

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
  // A rest parameter takes the value and the position, fused or stored.
  for (const v of m.values().map((...a) => a.length)) {
    console.log("rest fused", v);
  }
  for (const v of m.values().map((x, ...r) => r[0] / 2)) {
    console.log("rest after fused", v);
  }
  for (const v of m.values().map(restNamed)) {
    console.log("rest named fused", v);
  }
  for (const v of m.values().filter(restArrow)) {
    console.log("rest arrow fused", v);
  }
  console.log("rest stored", [...m.values().map((...a) => a.length)].join(","));
  console.log("rest after stored", [...m.values().map((x, ...r) => r[0] / 2)].join(","));
  console.log("rest named stored", [...m.values().map(restNamed)].join(","));
  console.log("rest arrow stored", [...m.values().filter(restArrow)].join(","));
  // The forms for a source whose callbacks may throw (the module's `E` forms).
  const big = (x) => {
    if (x > 9) {
      throw new Error("big");
    }
    return x;
  };
  try {
    console.log("E map", [...m.values().map(big).map((x, i) => x + i / 2)].join(","));
    console.log("E filter", [...m.values().map(big).filter((x, i) => i / 2 != 0.5)].join(","));
    console.log("E reduce", m.values().map(big).reduce((acc, x, i) => acc + i / 2, 0));
    console.log("E reduce first", m.values().map(big).reduce((acc, x, i) => acc + x * i / 2));
    console.log("E find", m.values().map(big).find((x, i) => i * 0.5 == 1));
    console.log("E some", m.values().map(big).some((x, i) => i / 2 == 0.5));
    console.log("E every", m.values().map(big).every((x, i) => i / 2 < 1));
    console.log("E flatMap", [...m.values().map(big).flatMap((x, i) => [i / 2])].join(","));
    m.values()
      .map(big)
      .forEach((x, i) => {
        console.log("E forEach", i / 2);
      });
  } catch (e) {
    console.log("caught", e.message);
  }
}

main();
