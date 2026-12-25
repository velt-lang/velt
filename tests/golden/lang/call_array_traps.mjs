// check: no leaks
// The object a method is called on stays while a trap of a proxy that stands for an array or a tuple
// gives the field it was read from another one. Such a proxy is the only one of the program: each way
// to read the array is a function of its own, as one the compiler can't follow would hide the others.
class Leaf {
  constructor(name) {
    this.name = name;
  }

  byIndex() {
    return numbers[0] == 9 ? "nine" : this.name;
  }

  byOf() {
    let sum = 0;
    for (const n of numbers) {
      sum += n;
    }
    return `${this.name} ${sum}`;
  }

  byMethod() {
    const at = numbers.at(0) ?? 0;
    return `${this.name} ${at} ${numbers.includes(2)}`;
  }

  bySpread() {
    const all = [...numbers];
    return `${this.name} ${all.length}`;
  }

  byMap() {
    const twice = numbers.map((n) => n * 2);
    return `${this.name} ${twice.join("-")}`;
  }

  byWrite() {
    written[0] = 5;
    return this.name;
  }

  byParam(xs) {
    const first = xs[0];
    return `${this.name} ${first}`;
  }

  byField(box) {
    const first = box.list[0];
    return `${this.name} ${first}`;
  }

  byTuple() {
    const second = pair[1];
    return `${this.name} ${second}`;
  }

  later(n) {
    return `${this.name} ${n}`;
  }
}

class Box {
  constructor(list) {
    this.list = list;
  }
}

class Holder {
  leaf = make();

  index() {
    return this.leaf.byIndex();
  }
  each() {
    return this.leaf.byOf();
  }
  method() {
    return this.leaf.byMethod();
  }
  spread() {
    return this.leaf.bySpread();
  }
  map() {
    return this.leaf.byMap();
  }
  write() {
    return this.leaf.byWrite();
  }
  param() {
    return this.leaf.byParam(numbers);
  }
  field(box) {
    return this.leaf.byField(box);
  }
  tuple() {
    return this.leaf.byTuple();
  }
  argument() {
    return this.leaf.later(numbers[1]);
  }
}

let made = 0;

function make() {
  made += 1;
  return new Leaf(`a leaf with a long name, number ${made}`);
}

const holder = new Holder();

const numbers = new Proxy([1, 2, 3], {
  get(t, k) {
    holder.leaf = make();
    return t[k];
  },
});
const written = new Proxy([1], {
  set(t, k, v) {
    holder.leaf = make();
    t[k] = v;
    return true;
  },
});
const pair = new Proxy(["a", 7], {
  get(t, k) {
    holder.leaf = make();
    return t[k];
  },
});

// How often the traps run is no matter here: the number before each call is that of the leaf it is
// called on.
function said(way, call) {
  holder.leaf = make();
  const expected = `number ${made}`;
  const got = call();
  console.log(way, got.replace(/, number \d+/, ""), got.includes(expected));
}

said("index", () => holder.index());
said("for of", () => holder.each());
said("method", () => holder.method());
said("spread", () => holder.spread());
said("map", () => holder.map());
said("write", () => holder.write());
said("param", () => holder.param());
said("field", () => holder.field(new Box(numbers)));
said("tuple", () => holder.tuple());
said("argument", () => holder.argument());
