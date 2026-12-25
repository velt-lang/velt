// check: no leaks
// A value read from a field and lent to a call, whose patterns read a proxied array that no
// expression names: the trap gives the field another value, and the call keeps the one it was given.
class Leaf {
  name;
  constructor(name) {
    this.name = name;
  }
}

class Holder {
  leaf;
  constructor(name) {
    this.leaf = new Leaf(name);
  }
}

const h = new Holder("first leaf, a long text for the heap");
let turn = 0;

function next() {
  turn += 1;
  h.leaf = new Leaf(`leaf ${turn}, a long text for the heap`);
}

function proxied(list) {
  return new Proxy(list, {
    get(t, k) {
      next();
      return t[k];
    },
  });
}

function byPattern(leaf, one) {
  const { a: [n] } = one;
  return `${leaf.name} ${n}`;
}

function byLoop(leaf, list) {
  let s = 0;
  for (const [n] of list) {
    s += n;
  }
  return `${leaf.name} ${s}`;
}

function byTuple(leaf, two) {
  const { p: [[n], t] } = two;
  return `${leaf.name} ${n} ${t}`;
}

function inLoop(leaf, x) {
  let s = 0;
  for (const [n] of x.l) {
    s += n;
  }
  return `${leaf.name} ${s}`;
}

function inPattern(leaf, x) {
  const { one: { a: [n] } } = x;
  return `${leaf.name} ${n}`;
}

function inMatch(leaf, x) {
  const { two: { p: [[n], t] } } = x;
  return `${leaf.name} ${n} ${t}`;
}

class Args {
  one;
  lists;
  two;
  constructor(n) {
    this.one = { a: n };
    this.lists = { l: [n, [5]] };
    this.two = { p: [n, "t"] };
  }
}

const args = new Args(proxied([1, 2, 3]));
let before = "";

/** `s` starts with the text of the value the field had at the call. */
function check(s) {
  console.log(s.startsWith(before), s.split(" ").at(-1));
  before = h.leaf.name;
}

function run() {
  before = h.leaf.name;
  check(byPattern(h.leaf, args.one));
  check(inPattern(h.leaf, args));
  check(byLoop(h.leaf, args.lists.l));
  check(inLoop(h.leaf, args.lists));
  check(byTuple(h.leaf, args.two));
  check(inMatch(h.leaf, args));
}

run();
