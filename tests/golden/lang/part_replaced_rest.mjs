// check: no leaks
// The rest of an array (`const [, ...r] = a.xs`), then a call that empties `a.xs` while `r`
// lives: `r`'s elements are shares, so their class is counted though nothing else shares it
// (#2537; it stopped with `ICE: a shared type was not counted`). Output checked against Node.
function heap(a        ) { return a + "-".repeat(40); }
function junk() { return heap("xxxxxxxxxxxxxxxxxxxxxxxxx").length; }
class Item { s         = heap("a"); }
class Holder { c       = new Item(); xs         = [new Item(), new Item(), new Item()]; }
const empty = (q        ) => { q.c = new Item(); q.c.s = heap("zzzzzzzz"); q.xs = []; junk(); };
function run(q        ) { empty(q); junk(); }
function t() {
  const a = new Holder();
  const [, ...r] = a.xs;
  run(a);
  junk();
  console.log(r.length, r[0].s.length, r[1].s.length, a.xs.length);
}
t();
