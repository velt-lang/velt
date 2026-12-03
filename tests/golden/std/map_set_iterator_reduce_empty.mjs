// Node twin of map_set_iterator_reduce_empty.velt.
// `reduce` without a start over an iterator with nothing left throws Node's `TypeError`, which a
// `catch` takes, as `Array.reduce`'s does (#3842).
function main() {
  const m = new Map([["a", 1]]);
  console.log(m.values().reduce((a, b) => a + b));
  const it = m.values();
  it.next();
  try {
    console.log(it.reduce((a, b) => a + b));
  } catch (e) {
    console.log("caught", e.name, e.message);
  }
  const empty = new Set();
  try {
    console.log(empty.values().reduce((a, b) => a + b));
  } catch (e) {
    console.log("caught", e.name, e.message);
  }
}

main();
