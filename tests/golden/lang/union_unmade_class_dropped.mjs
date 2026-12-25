// A union's member that runs code when it is dropped, a class of std's that no code makes: the
// drop of any value of the union may have to run it.
const maps = ["b", "a"];
console.log(maps.pop(), maps.length);

let slot = { s: 1 };
slot = { s: 2 };
console.log(slot.s);

function last(xs) {
  const x = xs[xs.length - 1];
  return typeof x === "number" ? x : -1;
}
console.log(last([1, 2]));
