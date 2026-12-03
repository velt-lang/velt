// Node twin of map_set_iterator_drop_nan.velt.
// `drop` of NaN is Node's `RangeError` (#3842), when the helper is made.
function main() {
  const s = new Set(["a", "b"]);
  console.log([...s.values().drop(1)].join(","));
  const d = s.values().drop(NaN);
  console.log("after", [...d].length);
}

main();
