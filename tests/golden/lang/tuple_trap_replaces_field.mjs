// Node twin of tuple_trap_replaces_field.velt: prints its .out.

// The ways of array_trap_replaces_field.velt that need a program of their own: a proxy that stands
// for a tuple, and an array a function is given and only writes.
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

function swap() {
  holder.leaf = make();
}

const pair =
  new Proxy([1, "x"], {
    get(t, k) {
      swap();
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
let total = 0;

function wayTuple(h) {
  const leaf = h.leaf;
  total += pair[0];
  console.log("tuple", leaf.name);
}

function wayWrittenParam(h, xs) {
  const leaf = h.leaf;
  xs[0] = total;
  console.log("written param", leaf.name);
}

// The conversion to a tuple reads the elements, which runs the trap: the leaves are counted from here.
made = 0;
for (let i = 0; i < 2; i++) {
  holder.leaf = make();
  wayTuple(holder);
  holder.leaf = make();
  wayWrittenParam(holder, written);
}
console.log(total);
