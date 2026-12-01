// Node twin of map_set_iterator_fused.velt.
// `for...of` over `map`/`filter` helpers of a `Map`'s or a `Set`'s iterator, which the compiler fuses into
// a loop over the iterator (#3842), as Node runs the helpers: each callback right before the body,
// positions, a live walk (adds and deletes), `break`, `continue` to a label, a throw, destructuring.

function main() {
  const m = new Map([
    ["a", 1],
    ["b", 2],
    ["c", 3],
    ["d", 4],
  ]);
  const log = [];
  for (const v of m.values().map((x, i) => {
    log.push(`map ${x}@${i}`);
    return x * 10;
  })) {
    log.push(`body ${v}`);
    if (v == 20) {
      m.set("e", 5);
    }
    if (v == 30) {
      m.delete("d");
    }
  }
  console.log(log.join(" | "));
  const out = [];
  for (const k of m
    .keys()
    .filter((k, i) => k != "b" && i < 4)
    .map((k) => k.toUpperCase())) {
    out.push(k);
    if (k == "C") {
      break;
    }
  }
  console.log(out.join(","));
  const twice = (x) => x * 2;
  let sum = 0;
  outer: for (const v of m.values().map(twice)) {
    for (const w of [1, 2]) {
      if (v == 4) {
        continue outer;
      }
      sum += v * w;
    }
  }
  console.log(sum);
  try {
    for (const v of m.values().map((x) => {
      if (x == 3) {
        throw new Error("three");
      }
      return x;
    })) {
      console.log("got", v);
    }
  } catch (e) {
    console.log("caught", e.message);
  }
  const s = new Set([5, 6, 7]);
  for (const [a, b] of s.entries().map(([x, y]) => [x, y * 2])) {
    console.log(a, b);
  }
}

main();
