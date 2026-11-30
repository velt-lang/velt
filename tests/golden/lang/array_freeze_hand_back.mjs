// Node twin of array_freeze_hand_back.velt: prints array_freeze_hand_back.out.
"use strict";
function note(what, v) {
  console.log("evaluated", what);
  return v;
}

const xs = [3, 1, 2];
Object.freeze(xs);
try {
  console.log(xs.sort().join(","));
} catch (e) {
  console.log("sort chained", e instanceof TypeError, e.message);
}
try {
  console.log(xs.fill(note("fill value", 0)).length);
} catch (e) {
  console.log("fill chained", e.message);
}
const calls = { n: 0 };
try {
  console.log(
    xs
      .sort((a, b) => {
        calls.n++;
        return a - b;
      })
      .join(","),
  );
} catch (e) {
  console.log("comparator first", calls.n > 0, e.message);
}
console.log(JSON.stringify(xs));

const empty = [];
Object.freeze(empty);
console.log(empty.sort().length, empty.reverse().length);
console.log(empty.fill(note("empty fill", 7)).length);
console.log(empty.fill(1, note("start", 0), note("end", 0)).join("|"));
console.log(empty.copyWithin(note("target", 0), note("from", 1)).length);
const kept = empty.sort();
console.log(kept.length, Object.isFrozen(kept));

const one = [5];
Object.freeze(one);
console.log(one.sort().join(","), one.reverse().concat([6]).join(","));
console.log(one.fill(9, 1).join(","), one.copyWithin(0, 1).join(","));

function sorted(ys) {
  return ys.sort();
}
console.log(sorted(one).length);
try {
  sorted(xs);
} catch (e) {
  console.log("returned", e.message);
}

class Bag {
  items = [2, 1];
  joined() {
    try {
      return this.items.sort().join(",");
    } catch (e) {
      return "field " + e.message;
    }
  }
}
const bag = new Bag();
console.log(bag.joined());
Object.freeze(bag.items);
console.log(bag.joined());

const open = [3, 1, 2];
console.log(open.sort().join(","), open.reverse().fill(0, 2).join(","));
