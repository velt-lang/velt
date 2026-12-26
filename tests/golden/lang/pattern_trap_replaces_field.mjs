// Node twin of pattern_trap_replaces_field.velt: prints its .out.

// A pattern that takes an array apart reads its elements, which runs a proxy's trap, and the trap
// gives a field another object. A const read from that field before keeps what it had.
class Leaf {
  name;
  constructor(name) {
    this.name = name;
  }
}

class Holder {
  leaf = make();
}

let made = 0;

function make() {
  made += 1;
  return new Leaf(`a leaf with a long name, number ${made}`);
}

const holder = new Holder();
const handler = {
  get(t, k) {
    holder.leaf = make();
    return t[k];
  },
};
const proxied = new Proxy([1, 2], handler);
const one = { a: proxied };
const list = [one];
const nested = [[proxied]];
let total = 0;

function wayConst(h) {
  const leaf = h.leaf;
  const { a: [n] } = one;
  total += n;
  console.log("const", leaf.name);
}

function wayNested(h) {
  const leaf = h.leaf;
  const [[[, n]]] = nested;
  total += n;
  console.log("nested", leaf.name);
}

function wayAssigned(h) {
  const leaf = h.leaf;
  let n = 0;
  ({ a: [n] } = one);
  total += n;
  console.log("assigned", leaf.name);
}

function wayForOf(h) {
  const leaf = h.leaf;
  for (const { a: [n] } of list) {
    total += n;
  }
  console.log("for of", leaf.name);
}

function wayForOfInner(h) {
  const leaf = h.leaf;
  for (const [[n]] of nested) {
    total += n;
  }
  console.log("for of inner", leaf.name);
}

function first({ a: [n] }) {
  return n;
}

function wayParameter(h) {
  const leaf = h.leaf;
  total += first(one);
  console.log("parameter", leaf.name);
}

for (let i = 0; i < 2; i++) {
  for (const way of [wayConst, wayNested, wayAssigned, wayForOf, wayForOfInner, wayParameter]) {
    made = 0;
    holder.leaf = make();
    way(holder);
  }
}
console.log(total);
