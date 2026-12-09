
class Bag {
  items = [4, 5, 6];
}

function make() {
  console.log("make");
  return [1, 2, 3];
}

function show(x, i, arr) {
  return `${x}@${i}/${arr.length}`;
}

function total(acc, x, i, arr) {
  return acc + x * arr[0];
}

function main() {
  const xs = [1, 2, 3];
  console.log(xs.map((x, i, arr) => x + arr.length));
  console.log(xs.reduce((acc, x, i, arr) => acc + arr[i], 0));
  console.log(xs.filter((x, i, arr) => arr.indexOf(x) === i && x > 1));
  xs.forEach((x, i, arr) => {
    if (i === 0) console.log("forEach", arr === xs, arr.length);
  });
  console.log(xs.some((x, i, arr) => arr[arr.length - 1] === x), xs.every((x, i, arr) => arr.includes(x)));
  console.log(xs.find((x, i, arr) => x === arr[1]), xs.findIndex((x, i, arr) => x === arr[2]));
  console.log(xs.findLast((x, i, arr) => x < arr.length), xs.findLastIndex((x, i, arr) => x > arr[0]));
  console.log(xs.flatMap((x, i, arr) => [x, arr.length]));
  console.log(xs.reduceRight((acc, x, i, arr) => acc + x * arr.length, 0));
  const typed = xs.map((x, i, arr) => `${x}/${arr.length}`);
  console.log(typed);
  console.log(make().map((x, i, arr) => x * arr.length));
  const bag = new Bag();
  console.log(bag.items.map((x, i, arr) => arr[arr.length - 1 - i]));
  const words = ["a", "bb"];
  console.log(words.map((w, i, all) => all.join("-") + w));
  console.log(xs.reduce((a, x, i, arr) => a + x * arr.length));
  console.log(xs.map(show), xs.reduce(total, 0), make().map(show));
}

main();
