// Generators on a cycle with an object the cycle collector tracks, in a program whose trace glue looks
// into them (it has a `WeakMap`): a generator's block is not one of the collector's objects, so a
// collection leaves it, and the cycle, alone. Output checked against Node.
class A {
  i;
  name;
  self = null;
  g = null;
  all = [];

  constructor(i) {
    this.i = i;
    this.name = `name, a string on the heap: ${i}`;
    this.self = this;
  }
}

let closed = 0;

function* plain(a) {
  yield a.i;
  yield a.name.length;
}

function* closing(a) {
  try {
    yield a.i;
    yield a.name.length;
  } finally {
    closed++;
  }
}

function make(i, keep) {
  const a = new A(i);
  const g = i % 2 === 0 ? plain(a) : closing(a);
  let s = g.next().value ?? 0;
  // Shared, and released while shared.
  a.all.push(g);
  a.all.push(g);
  a.all.pop();
  a.g = g;
  if (i % 1000 === 0) {
    keep.push(a);
  }
  return s;
}

class Key {
  v = 1;
}

function main() {
  const weak = new WeakMap();
  const k = new Key();
  weak.set(k, new Key());
  const keep = [];
  let sum = 0;
  for (let i = 0; i < 10000; i++) {
    sum += make(i, keep);
  }
  let rest = 0;
  for (const a of keep) {
    rest += a.g?.next().value ?? 0;
  }
  console.log(sum, rest, keep.length, weak.has(k), closed);
}

main();
