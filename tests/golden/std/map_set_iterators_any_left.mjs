// Node twin of map_set_iterators_any_left.velt.
function first(x) {
  for (const v of x) {
    return v;
  }
  return -1;
}

function sumTo2(x) {
  let n = 0;
  for (const v of x) {
    n += v;
    if (v == 2) {
      break;
    }
  }
  return n;
}

function main() {
  const m = new Map([[1, 1], [2, 2], [3, 3], [10, 10], [20, 20]]);
  const it = m.values();
  console.log(sumTo2(it), sumTo2(it));
  const m2 = new Map([[1, 1], [2, 2], [3, 3]]);
  const it2 = m2.values();
  console.log(first(it2), first(it2), first(it2), first(it2));
  const m3 = new Map([["a", 1], ["b", 2], ["c", 3]]);
  const it3 = m3.keys();
  const out = [];
  for (const k of it3) {
    out.push(`${k}`);
    if (k == "a") {
      m3.delete("b");
    }
  }
  console.log(out.join(","));
  const s = new Set(["x", "y"]);
  const it4 = s.values();
  for (const v of it4) {
    if (v == "x") {
      s.add("z");
    }
    console.log("set", v);
  }
}

main();
