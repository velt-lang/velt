// Node twin of generator_iterator_helpers.velt.
const log = [];
function* nat() {
  let i = 0;
  try {
    while (true) {
      yield i++;
    }
  } finally {
    log.push("closed at " + i);
  }
}
function* words(...ws) {
  for (const w of ws) {
    yield w;
  }
}
class Tree {
  constructor(v, kids = []) {
    this.v = v;
    this.kids = kids;
  }
  v;
  kids;
  *all() {
    yield this;
    for (const k of this.kids) {
      yield* k.all();
    }
  }
}
console.log(
  nat().filter((x) => x % 2 === 1).map((x) => x * x).drop(1).take(3).toArray(),
  log
);
console.log(nat().take(5).reduce((a, b) => a + b), nat().take(4).reduce((a, b) => a + b, "s"));
console.log(nat().some((x) => x > 4), nat().every((x) => x < 3), nat().find((x) => x > 6));
console.log([...nat().take(3).flatMap((x) => [x, -x])], [...words("a", "bc").map((w) => w.length)]);
words("x", "y").forEach((w, i) => console.log(w, i));
console.log(log.length, log.at(-1));
const lazy = nat().map((x) => {
  log.push("map " + x);
  return x * 10;
});
console.log(log.length);
for (const x of lazy) {
  if (x === 20) {
    break;
  }
}
console.log(log.slice(-4), lazy.next().done);
const root = new Tree(1, [new Tree(2, [new Tree(3)]), new Tree(4)]);
const big = root.all().filter((t) => t.v > 1).toArray();
console.log(big.map((t) => t.v), big[0] === root.kids[0], root.all().toArray().length);
const g = nat();
console.log(g.next().value, g.take(2).toArray(), g.next());
const h = nat();
h.next();
const rest = h.map((x) => x + 100);
console.log(rest.next().value, h.next().value, rest.next().value);
function* fails() {
  yield 1;
  throw new RangeError("body");
}
try {
  fails().map((x) => x + 1).toArray();
} catch (e) {
  console.log(e.name, e.message);
}
try {
  nat().map((x) => {
    if (x === 2) {
      throw new TypeError("callback");
    }
    return x;
  }).toArray();
} catch (e) {
  console.log(e.name, log.at(-1));
}
function* objects() {
  for (let i = 0; i < 5; i++) {
    yield { n: i, text: "object " + i };
  }
}
const kept = objects().filter((o) => o.n % 2 === 0).filter((o) => o.n > 0).toArray();
console.log(kept, objects().drop(3).toArray(), objects().drop(9).toArray());
