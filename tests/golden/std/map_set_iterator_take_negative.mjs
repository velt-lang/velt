// Node twin of map_set_iterator_take_negative.velt.
// `take` of a count below zero is Node's `RangeError` (#3842), when the helper is made; a count
// between -1 and 0 is 0.
function main() {
  const m = new Map([
    [1, 1],
    [2, 2],
  ]);
  console.log([...m.values().take(-0.5)].length);
  console.log("before");
  const t = m.values().take(-1);
  console.log("after", [...t].length);
}

main();
