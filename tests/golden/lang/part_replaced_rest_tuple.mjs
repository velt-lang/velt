// check: no leaks
// As `part_replaced_rest` (#2537), with elements that are tuples holding the class: the
// shares of the rest's tuples share the class, so it is counted. Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class Item { s         = heap("a"); }
class Holder {
  c       = new Item();
  xs                   = [[new Item(), 1], [new Item(), 2], [new Item(), 3]];
}
const empty = (q        ) => { q.c = new Item(); q.c.s = heap("zzzzzzzz"); q.xs = []; junk(); };
function run(q        ) { empty(q); junk(); }
function t() {
  const a = new Holder();
  const [, ...r] = a.xs;
  run(a);
  junk();
  console.log(r.length, r[0][0].s.length, r[1][0].s.length, a.xs.length);
}
t();
