// Node twin of array_trap_replaces_field.velt: prints its .out.

class Leaf {
  kids;
  constructor(name) {
    this.name = name;
    this.kids = [`${name}, a kid of it`];
  }
  text() {
    return `${this.name} / ${this.kids[0]}`;
  }
}

class Holder {
  leaf = make();
  maybe = null;
}

let made = 0;

function make() {
  made += 1;
  return new Leaf(`a leaf with a long name, number ${made}`);
}

const holder = new Holder();

function swap() {
  holder.leaf = make();
  holder.maybe = null;
}

const list = new Proxy([1, 2, 3], {
  get(t, k) {
    if (k === "0") {
      swap();
    }
    return t[k];
  },
});
const written = new Proxy([1], {
  set(t, k, v) {
    swap();
    t[k] = v;
    return true;
  },
});
const sized = new Proxy([true], {
  get(t, k) {
    if (k === "length") {
      swap();
    }
    return t[k];
  },
});
const record = new Proxy({ a: 1 }, {
  get(t, k) {
    swap();
    return t[k];
  },
});

class Box {
  items = list;
}

const box = new Box();
let total = 0;

function wayIndex(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  if (list[0] === 9) {
    total += 1;
  }
  console.log("index", leaf.text(), maybe === null ? "none" : maybe.text());
}

function wayForOf(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  for (const x of list) {
    total += x;
  }
  console.log("for of", leaf.text(), maybe === null ? "none" : maybe.text());
}

function wayAt(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  total += list.at(0) ?? 0;
  console.log("at", leaf.text(), maybe === null ? "none" : maybe.text());
}

function wayDestructured(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  const [x] = list;
  total += x;
  console.log("destructured", leaf.text(), maybe === null ? "none" : maybe.text());
}

function wayLength(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  total += sized.length;
  console.log("length", leaf.text(), maybe === null ? "none" : maybe.text());
}

function wayIncludes(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  if (list.includes(1)) {
    total += 1;
  }
  console.log("includes", leaf.text(), maybe === null ? "none" : maybe.text());
}

function wayField(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  total += box.items[0];
  console.log("field", leaf.text(), maybe === null ? "none" : maybe.text());
}

function first(xs) {
  return xs[0];
}

function wayParam(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  total += first(list);
  console.log("param", leaf.text(), maybe === null ? "none" : maybe.text());
}

function firstOf(xs) {
  return xs.at(0);
}

function wayGeneric(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  total += firstOf(list) ?? 0;
  console.log("generic", leaf.text(), maybe === null ? "none" : maybe.text());
}

function wayAlias(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  const xs = list;
  total += xs[0];
  console.log("alias", leaf.text(), maybe === null ? "none" : maybe.text());
}

function wayWritten(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  written[0] = total;
  console.log("written", leaf.text(), maybe === null ? "none" : maybe.text());
}

function wayRecord(h) {
  const leaf = h.leaf;
  const maybe = h.maybe;
  total += record.a;
  console.log("record", leaf.text(), maybe === null ? "none" : maybe.text());
}

for (let i = 0; i < 2; i++) {
  holder.maybe = make();
  wayIndex(holder);
  holder.maybe = make();
  wayForOf(holder);
  holder.maybe = make();
  wayAt(holder);
  holder.maybe = make();
  wayDestructured(holder);
  holder.maybe = make();
  wayLength(holder);
  holder.maybe = make();
  wayIncludes(holder);
  holder.maybe = make();
  wayField(holder);
  holder.maybe = make();
  wayParam(holder);
  holder.maybe = make();
  wayGeneric(holder);
  holder.maybe = make();
  wayAlias(holder);
  holder.maybe = make();
  wayWritten(holder);
  holder.maybe = make();
  wayRecord(holder);
}
console.log(total);
