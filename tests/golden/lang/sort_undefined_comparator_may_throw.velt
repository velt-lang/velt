// The comparator of a sort never sees an `undefined` element, and those come last (#7066): also one
// that is a parameter or a variable, or throws.
type Item = number | undefined;

function by(xs: Item[], cmp: (a: Item, b: Item) => number): Item[] {
  return xs.sort(cmp);
}

function copied(xs: Item[], cmp: (a: Item, b: Item) => number): Item[] {
  return xs.toSorted(cmp);
}

function up(a: Item, b: Item): number {
  if (a === undefined || b === undefined) {
    throw new Error("undefined seen");
  }
  return a - b;
}

console.log(by([3, undefined, 1], up));
console.log(copied([undefined, 2, undefined, 1], up));
console.log([undefined, 5, 4].sort(up));
const cmp = (a: Item, b: Item): number => up(b, a);
console.log([1, undefined, 2].toSorted(cmp));

const words: (string | undefined)[] = ["b", undefined, "a"];
try {
  words.sort((a, b) => {
    throw new Error(`${a} and ${b}`);
  });
} catch (e) {
  console.log(e.message.includes("undefined"), words);
}
