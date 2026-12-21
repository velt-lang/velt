// Node twin of for_in_record_walk_place.velt.
// `for (k in r)` over a `Record<string, V>` walked live keeps its place in a struct the loop
// replaces at each step (std/prelude/record_walk.velt): `continue` and a labeled `continue` step
// on, `break` leaves the place behind, and the walk sees what Node sees when the body adds keys
// (growing the record past its table), when the record's entries were renumbered by deletes
// before the loop (its order kept in segments), and when two walks of one record nest. Every
// body here runs no code of the program and deletes nothing, so each loop is the live walk.

const r = { a: 1, b: 2, c: 3, d: 4, e: 5 };

// `continue` skips to the next key.
const odd = [];
for (const k in r) {
  if (r[k] % 2 == 0) continue;
  odd.push(k);
}
console.log("continue", odd.join(","));

// A labeled `continue` from an inner walk steps the outer one.
const firsts = [];
outer: for (const k in r) {
  for (const j in r) {
    if (j == k) continue outer;
    firsts.push(k + j);
  }
}
console.log("labeled continue", firsts.join(","));

// `break`, then a second walk from the start.
let stopped = "";
for (const k in r) {
  stopped = k;
  if (k == "c") break;
}
const again = [];
for (const k in r) again.push(k);
console.log("break", stopped, again.join(","));

// Keys added during the walk are not visited, also when the record grows past its table.
const grow= { x: 0, y: 1 };
const visited = [];
for (const k in grow) {
  visited.push(k);
  for (let i = 0; i < 40; i++) grow[`${k}${i}`] = i;
}
console.log("grown", visited.join(","), Object.keys(grow).length);

// Entries renumbered before the loop (deletes, then compaction), keys added after them, and keys
// added during the walk.
const seg= {};
for (let i = 0; i < 30; i++) seg[`s${i}`] = i;
for (let i = 0; i < 25; i++) delete seg[`s${i}`];
for (let i = 0; i < 4; i++) seg[`t${i}`] = i;
const order = [];
for (const k in seg) {
  order.push(k);
  seg[`u${k}`] = 1;
}
console.log("renumbered", order.join(","));
console.log("after", Object.keys(seg).join(","));

// Nested walks of the same record, the inner one adding keys.
const pair= { p: 1, q: 2 };
const nested = [];
for (const k in pair) {
  for (const j in pair) {
    nested.push(k + j);
    pair[k + j] = 0;
  }
}
console.log("nested", nested.join(","), Object.keys(pair).join(","));

// An empty record, and one emptied before its walk.
const none= {};
let count = 0;
for (const k in none) count++;
const emptied= { a: 1 };
delete emptied.a;
for (const k in emptied) count++;
console.log("empty", count);

// Values that are written during the walk keep the walk's order.
const scaled= { m: 1, n: 2, o: 3 };
for (const k in scaled) scaled[k] = scaled[k] * 10;
console.log("written", JSON.stringify(scaled));
