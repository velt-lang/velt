class Item {
  constructor(deep) {
    this.deep = deep;
  }
}

function twice(xs) {
  return xs.map((x) => x * 2).filter((x) => x > 2);
}

function inner(xs) {
  const down = xs.toSorted((a, b) => b.deep - a.deep);
  return down.map((x) => x.deep + 0);
}

function sorted(xs) {
  xs.sort((a, b) => a.deep - b.deep);
  return [...twice(inner(xs)), 0];
}

const xs = [new Item(3), new Item(1), new Item(2)];
const shape = {
  get kind() {
    return "items";
  },
  all() {
    return sorted(xs);
  },
};
console.log(shape.kind, shape.all().join(" "), xs.map((x) => `${x.deep}`).join(" "));
