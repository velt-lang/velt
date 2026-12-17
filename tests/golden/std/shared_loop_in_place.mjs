class Item {
  constructor(n) {
    this.n = n;
  }
}
function main() {
  const arr = [];
  for (let i = 0; i < 100; i++) arr.push(new Item(i));
  let total = 0;
  for (let r = 0; r < 50; r++) {
    for (const x of arr) total += x.n;
  }
  let first = 0;
  for (const x of arr) {
    if (x === arr[0]) first++;
  }
  console.log("array", total, first);
  const set = new Set([new Item(1), new Item(2), new Item(3)]);
  let found = 0;
  for (let r = 0; r < 50; r++) {
    for (const x of set) {
      if (set.has(x)) found++;
    }
  }
  console.log("set", found);
  const map = new Map([
    [new Item(1), 10],
    [new Item(2), 20],
  ]);
  let sum = 0;
  for (let r = 0; r < 50; r++) {
    for (const [k, v] of map) {
      if (map.get(k) === v) sum += v;
    }
  }
  console.log("map", sum);
}
main();
