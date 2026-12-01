// Node twin of map_set_iterator_helper_any_first.velt.
// A loop and a spread through `any` written before the program makes its first iterator helper
// still take one (#3842): the program is checked again with the helper's class loaded.
function loopAny(x) {
  const out = [];
  for (const v of x) {
    out.push(`${v}`);
    if (v == "B") {
      break;
    }
  }
  return out.join(",");
}

function spreadAny(x) {
  return [...x].join(",");
}

function main() {
  const m = new Map([
    ["a", 1],
    ["b", 2],
    ["c", 3],
  ]);
  const h = m.keys().map((k) => k.toUpperCase());
  console.log(loopAny(h), `[${spreadAny(h)}]`);
  console.log(spreadAny(m.values().filter((v) => v > 1)), loopAny([1, 2]));
}

main();
