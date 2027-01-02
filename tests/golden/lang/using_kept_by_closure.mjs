Symbol.dispose ??= Symbol("Symbol.dispose");
class File {
  open = true;
  constructor(id) {
    this.id = id;
  }
  [Symbol.dispose]() {
    this.open = false;
    console.log("end", this.id);
  }
  next() {
    this.id++;
  }
}
class Faulty {
  id = 1;
  [Symbol.dispose]() {
    throw new Error(`end ${this.id}`);
  }
}
const pool = [];
class Pooled {
  id = 1;
  [Symbol.dispose]() {
    pool.push(this);
    console.log("back", this.id);
  }
}
class Own {
  id = 1;
  read = null;
  [Symbol.dispose]() {
    this.read = null;
    console.log("own", this.id);
  }
}
class Page {
  name = "page";
}
class Holder {
  read = () => 0;
}

// `using x = value` followed by the rest of its block.
function using(value, rest) {
  try {
    return rest(value);
  } finally {
    value?.[Symbol.dispose]();
  }
}

function returned() {
  return using(new File(1), (f) => {
    f.id = 2;
    const read = () => f.id;
    f.next();
    f.id += 2;
    return read;
  });
}
console.log("returned", returned()());

function maybe(n) {
  return using(n > 0 ? new File(n) : null, (f) => {
    const read = () => f?.id ?? -1;
    if (f != null) f.id = 7;
    return read;
  });
}
console.log("maybe", maybe(1)(), maybe(0)());

function several() {
  const reads = [];
  const page = new Page();
  using(new File(1), (f) => {
    reads.push(
      () => f.id,
      () => {
        f.id++;
        return f.id + page.name.length;
      },
    );
    f.id = 5;
  });
  console.log("several", reads[0](), reads[1](), reads[0]());
}
several();

function field() {
  const h = new Holder();
  using(new File(3), (f) => {
    h.read = () => f.id;
    f.id = 4;
  });
  console.log("field", h.read());
}
field();

function copied() {
  return using(new Own(), (o) => {
    const read = () => o.id;
    o.read = read;
    const out = o.read;
    o.id = 6;
    return out;
  });
}
console.log("copied", copied()());

function rounds() {
  const reads = [];
  for (let i = 0; i < 3; i++) {
    using(new File(i), (f) => {
      reads.push(() => f.id * 10);
      f.id += 5;
      if (i == 1) return;
      console.log("round", i);
    });
  }
  console.log("rounds", reads.map((r) => r()).join());
}
rounds();

function leaves(n, reads) {
  return using(new File(n), (f) => {
    reads.push(() => f.id);
    f.id = 20 + n;
    if (n == 1) return f.id;
    if (n == 2) throw new Error("left");
    f.id = 30;
    return 0;
  });
}
function left() {
  const reads = [];
  for (const n of [1, 2, 3]) {
    try {
      console.log("leaves", leaves(n, reads));
    } catch (e) {
      console.log(String(e));
    }
  }
  console.log("left", reads.map((r) => r()).join());
}
left();

function throws() {
  const reads = [];
  try {
    using(new Faulty(), (f) => {
      reads.push(() => f.id);
      f.id = 5;
    });
  } catch (e) {
    console.log(String(e));
  }
  console.log("throws", reads[0]());
}
throws();

function* counted(reads) {
  const f = new File(1);
  try {
    reads.push(() => f.id);
    f.id = 5;
    yield f.id;
    f.id = 6;
    yield f.id;
  } finally {
    f[Symbol.dispose]();
  }
}
function generated() {
  const reads = [];
  for (const n of counted(reads)) console.log(n);
  for (const n of counted(reads)) {
    console.log(n);
    break;
  }
  console.log("generated", reads.map((r) => r()).join());
}
generated();

function pooled() {
  const reads = [];
  for (let i = 0; i < 3; i++) {
    using(pool.pop() ?? new Pooled(), (p) => {
      reads.push(() => p.id);
      p.id += 5;
    });
  }
  console.log("pooled", reads.map((r) => r()).join(), pool.length);
  pool.length = 0;
  console.log(reads[1]());
}
pooled();

function held() {
  const o = new File(8);
  const reads = [];
  using(o, (f) => {
    reads.push(() => f.id);
    f.id = 9;
    console.log(f.open);
  });
  console.log("held", reads[0](), o.id, o.open);
}
held();

function nested() {
  const makes = [];
  using(new File(1), (a) => {
    using(new File(2), (b) => {
      makes.push(() => () => a.id * 10 + b.id);
      b.id = 3;
      a.id = 4;
    });
    console.log("between");
  });
  console.log("nested", makes[0]()());
}
nested();
