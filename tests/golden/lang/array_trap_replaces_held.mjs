// Node twin of array_trap_replaces_held.velt: prints its .out.

// A trap of a proxied array replaces a value that a const, a loop's variable or a parameter of the
// function that reads the array still holds: each keeps what it had.
class Leaf {
  name;
  kid = null;
  constructor(name) {
    this.name = name;
  }
}

let made = 0;

function text() {
  made += 1;
  return `a text with a long name, number ${made}`;
}

function make() {
  const leaf = new Leaf(text());
  leaf.kid = new Leaf(text());
  return leaf;
}

class Holder {
  leaf = make();
  leaves = [make(), make()];
  texts = [text(), text()];
}

const holder = new Holder();

// The first trap of a way replaces the values: how many run is not the same in Node.
let armed = false;

function swap() {
  if (!armed) {
    return;
  }
  armed = false;
  holder.leaf = make();
  holder.leaves[0] = make();
  holder.leaves[1] = make();
  holder.texts[0] = text();
  holder.texts[1] = text();
}

const handler = {
  get(t, k) {
    swap();
    return t[k];
  },
  set(t, k, v) {
    swap();
    t[k] = v;
    return true;
  },
};
const numbers = new Proxy([1, 2, 3], handler);
let total = 0;

function inConst(h) {
  const leaf = h.leaf;
  total += numbers[0];
  return leaf.name;
}

function byWrite(h) {
  const leaf = h.leaf;
  numbers[1] = 2;
  return leaf.name;
}

function byLength(h) {
  const leaf = h.leaf;
  total += numbers.length;
  return leaf.name;
}

function byPattern(h) {
  const leaf = h.leaf;
  const [n] = numbers;
  total += n;
  return leaf.name;
}

function inWalk(h) {
  let names = "";
  let leaf = h.leaf;
  while (leaf !== null) {
    total += numbers[0];
    names += leaf.name;
    leaf = leaf.kid;
  }
  return names;
}

function inElement(h) {
  const leaf = h.leaves[0];
  total += numbers[0];
  return leaf.name;
}

function inForOf(h) {
  let names = "";
  for (const leaf of h.leaves) {
    total += numbers[0];
    names += leaf.name;
  }
  return names;
}

function inPattern(h) {
  const { leaf, leaves: [first] } = h;
  total += numbers[0];
  return leaf.name + first.name;
}

function lengthOf(s, xs) {
  return xs[1] + s.charCodeAt(s.length - 1);
}

function inArgument(h) {
  return String(lengthOf(h.leaf.name, numbers));
}

const ways = [
  inConst, byWrite, byLength, byPattern, inWalk, inElement, inForOf, inPattern, inArgument,
];
for (let i = 0; i < 2; i++) {
  for (const way of ways) {
    made = 0;
    armed = true;
    swap();
    armed = true;
    console.log(way(holder));
  }
}
console.log(total);
