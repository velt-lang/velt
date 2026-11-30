// Node twin of map_set_iterator_reduce_empty.velt.
// `reduce` without a start over an iterator with nothing left is Node's `TypeError` (#3842).
function main() {
  const m = new Map([["a", 1]]);
  console.log(m.values().reduce((a, b) => a + b));
  const it = m.values();
  it.next();
  console.log("before");
  console.log(it.reduce((a, b) => a + b));
}

main();
