// Node twin of generator_inferred_result.velt.
function* two() {
  yield 1;
  yield 2;
}
class Range {
  constructor(n) {
    this.n = n;
  }
  n;
  *[Symbol.iterator]() {
    for (let i = 0; i < this.n; i++) yield i;
  }
}
class Bag {
  items = ["a"];
  *each() {
    yield* this.items;
  }
  static *down(n) {
    while (n--) yield { n, s: "x" };
  }
  async *later() {
    yield* this.items;
    yield Promise.resolve("p");
  }
}
console.log([...two()], [...new Range(3)], [...new Bag().each()], [...Bag.down(2)]);
for await (const s of new Bag().later()) console.log(s);
function* mixed(b) {
  yield 1;
  if (b) yield "a";
  yield null;
}
function* gaps() {
  yield 1;
  yield;
  yield void 0;
}
function* none() {
}
function* bare() {
  yield;
}
function* objects(b) {
  if (b) yield { a: 1 };
  else yield { a: 2, b: "x" };
  yield { a: 3 };
}
function* lists() {
  yield [1];
  yield [];
  yield () => 1;
}
console.log([...mixed(true)], [...gaps()], [...none()], [...bare()], [...objects(true), ...objects(false)]);
console.log([...lists()].map((x) => typeof x === "function" ? x() : x));
function* pairs(m) {
  for (const [k, v] of m) yield [k, v];
}
function* take(xs, n) {
  if (n <= 0) return;
  for (const x of xs) {
    yield x;
    if (--n <= 0) return;
  }
}
function* early() {
  yield* late();
  yield 9;
}
function* late() {
  yield* two();
}
export function* fibs() {
  let [x, y] = [0, 1];
  for (; ; ) {
    yield x;
    [x, y] = [y, x + y];
  }
}
console.log([...pairs(/* @__PURE__ */ new Map([["k", 1]]))], [...early()], [...take(fibs(), 8)]);
function sum(xs) {
  let t = 0;
  for (const x of xs) t += x;
  return t;
}
const anyRange = new Range(3);
const [p, q = 9, ...rest] = two();
console.log(sum(new Range(4)), [...anyRange], new Set(new Range(3)), Math.max(...new Range(5)), p, q, rest);
console.log(Array.from(new Range(2), (x) => x * 2));
function* closing() {
  try {
    yield 1;
    yield 2;
  } finally {
    console.log("closed");
  }
}
for (const x of closing()) {
  console.log(x);
  break;
}
const it = two();
console.log(it.next(), it.next(), it.next());
function* failing(n) {
  yield n;
  if (n > 1) throw new RangeError("big");
}
try {
  for (const x of failing(5)) console.log(x);
} catch (e) {
  console.log(String(e));
}
class Poem {
  *lines() {
    yield "one";
  }
  *[Symbol.iterator]() {
    yield* this.lines();
  }
}
class Tree {
  constructor(name) {
    this.name = name;
  }
  name;
  *walk() {
    yield this.name;
    for (const k of this.kids) yield* k.walk();
  }
  *names() {
    for (const n of this.walk()) yield n.toUpperCase();
  }
}
class Leaf extends Tree {
  kids = [];
}
class Branch extends Tree {
  constructor(name, kids) {
    super(name);
    this.kids = kids;
  }
  kids;
  *names() {
    yield "!";
    yield* super.names();
  }
}
const lines = new Poem();
console.log([...lines.lines()], [...new Poem()], [...new Branch("r", [new Leaf("a"), new Leaf("b")]).names()]);
function* locals() {
  const xs = [3, 1, 2];
  xs.sort((a, b) => a - b);
  yield xs.length;
  yield* xs.map((x) => x * 2);
  let i = 0;
  while (i < 2) yield i++;
}
function outer(n) {
  function* inner() {
    for (let i = 0; i < n; i++) yield i * n;
  }
  return [...inner()];
}
console.log([...locals()], outer(3));
class Evens {
  async *[Symbol.asyncIterator]() {
    yield 2;
  }
  *[Symbol.iterator]() {
    yield 4;
  }
}
const step = 3;
const steps = {
  *[Symbol.iterator]() {
    for (let i = 0; i < 9; i += step) yield i;
  }
};
for await (const x of new Evens()) console.log(x);
console.log([...new Evens()], [...steps]);
