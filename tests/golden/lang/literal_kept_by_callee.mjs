// See the .velt.
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const spawn = (p) => p;

// `Opt` is a counted type: an object of it is held as `any`, and compared.
const seen = { n: 1, more: 2 };
const wide = seen;
const other = { n: 1 };

/** Writes over what the last call's frame held. */
function over(n) {
  const xs = [n, n + 1, n + 2, n + 3];
  const o = { n: xs[0], name: "over" + n, at: { x: n } };
  return n > 0 ? over(n - 1) + (o.n ?? 0) + o.name .length : xs.length;
}

let global = null;
const list = [];
const byName = new Map ();
const anys = [];

class Keeper {
  opt = {};
  at = null;
  constructor(first) {
    if (first) {
      this.opt = first;
    }
  }
  keep(p) {
    this.opt = p;
  }
  keepPart(p) {
    this.at = p.at ?? null;
  }
  copy(p) {
    this.opt = { ...this.opt, ...p };
  }
  read(p) {
    return (p.n ?? 0) + (p.name?.length ?? 0) + (p.at ? p.at.x : 0) + (p.go ? p.go() : 0);
  }
}

class Base {
  take(p) {
    return p.n ?? -1;
  }
}

class Sub extends Base {
  last = null;
           take(p) {
    this.last = p;
    return super.take(p) + 100;
  }
}

function setGlobal(p) {
  global = p;
}

function push(p) {
  list.push(p);
}

function inMap(k, p) {
  byName.set(k, p);
}

function asAny(p) {
  anys.push(p);
}

function closure(p) {
  return () => (p.name ?? "") + p.n;
}

function closureFirst(p) {
  const read = () => (later.name ?? "") + later.n;
  const later = p;
  return read;
}

function same(p) {
  return p;
}

function chosen(p, q, first) {
  const r = first ? p : q;
  return r;
}

function alias(p) {
  const q = p;
  const r = q;
  r.n = (r.n ?? 0) + 1;
  list.push(r);
}

function through(p, deep) {
  if (deep > 0) {
    through(p, deep - 1);
  } else {
    push(p);
  }
}

function reads(p, deep) {
  return deep > 0 ? reads(p, deep - 1) + 1 : p.n ?? 0;
}

function taken({ n, name, at }) {
  return `${n} ${name} ${at?.x}`;
}

function rest(p) {
  const { n, ...others } = p;
  return others.name + " " + n;
}

function replaced(p) {
  const old = p.name;
  p = { name: "new" };
  over(3);
  return old + " " + p.name;
}

function written(p) {
  p.n = 5;
  p.name = "w" + p.n;
  p.at = { x: 9 };
  return p.n + p.name.length + p.at.x;
}

function refuses(p) {
  if ((p.n ?? 0) > 1) {
    throw new Error("refused " + p.name);
  }
  return p.n ?? 0;
}

function* steps(p) {
  yield p.n ?? 0;
  yield p.at?.x ?? 0;
}

async function later(p) {
  await sleep(0);
  over(4);
  return `${p.name} ${p.at?.x}`;
}

class Shelf {
  held = [];
  give(p) {
    this.held.push(p);
  }
}

class Counts {
  sum = 0;
  give(p) {
    this.sum += p.n ?? 0;
  }
}

// Functions that are also values take what they are given as any function value does.
function storeAny(p) {
  anys.push(p);
}

function storeLater(p) {
  readers.push(() => p.name + "!");
}

function storeSecond(p) {
  const q = p;
  if ((q.n ?? 0) > 0) {
    global = q;
  }
  return p.n ?? 0;
}

function storeThrown(p) {
  throw new Refused(p);
}

function handOn(p) {
  return (p.n ?? 0) > 0 ? p : null;
}

class Refused extends Error {
  opt;
  constructor(p) {
    super("refused");
    this.opt = p;
  }
}

const readers = [];
const stores = [storeAny, storeLater, setGlobal, storeThrown];
const second = storeSecond;
const hands = handOn;

function calls(f) {
  f({ n: 40, name: "called" });
}

async function number(n) {
  await sleep(0);
  return over(3) > 0 ? n : 0;
}

function both(p, n, q) {
  return `${p.name} ${p.at?.x} ${n} ${q.name}`;
}

function* yields() {
  yield both({ name: "y" + 1, at: { x: 1 } }, yield "first", { name: "z" + 1 }) + (yield "second");
}

async function main() {
  console.log(wide.n, seen === other);
  const k = new Keeper();
  k.keep({ n: 1, name: "a" + 1, at: { x: 1 } });
  over(5);
  console.log("field", k.opt.n, k.opt.name, k.opt.at?.x);
  k.keepPart({ at: { x: 2 }, name: "gone" + 2 });
  over(5);
  console.log("part", k.at?.x);
  k.copy({ name: "copied" + 3 });
  over(5);
  console.log("copy", k.opt.n, k.opt.name);
  const made = new Keeper({ n: 4, name: "ctor" + 4 });
  over(5);
  console.log("constructor", made.opt.name);
  setGlobal({ name: "global" + 5 });
  push({ n: 6 });
  push({ n: 6 });
  inMap("k", { name: "map" + 7 });
  asAny({ name: "any" + 8 });
  asAny({ name: "any" + 8 });
  over(5);
  console.log("module", global .name, list[0].n, list[0] === list[1], byName.get("k") .name);
  console.log("any", anys[0].name, anys[0] === anys[1]);
  const f = closure({ n: 9, name: "closure" });
  const f2 = closureFirst({ n: 8, name: "before" });
  const s = same({ n: 10, name: "same" + 10 });
  const c = chosen({ name: "first" + 1 }, { name: "second" + 1 }, list.length > 50);
  over(5);
  console.log(f(), f2(), s.name, c.name);
  alias({ n: 11 });
  through({ n: 12, name: "deep" }, 3);
  over(5);
  console.log("list", list.map((x) => x.n).join());
  calls((p) => list.push(p));
  calls((p) => void k.keep(p));
  over(5);
  console.log("function value", list[list.length - 1].name, k.opt.n);
  const all = [new Base(), new Sub()];
  let sum = 0;
  for (const b of all) {
    sum += b.take({ n: 13, name: "method" + 13 });
  }
  over(5);
  console.log("override", sum, (all[1]).last?.name);
  const g = steps({ n: 14, at: { x: 15 } });
  over(5);
  console.log("generator", [...g].join());
  const p1 = later({ name: "async" + 16, at: { x: 16 } });
  over(5);
  console.log(await p1);
  const p2 = spawn(later({ name: "task" + 17, at: { x: 17 } }));
  over(5);
  console.log(await p2);

  // Where the parameter is taken as a value's or an interface's is.
  const shelf = new Shelf();
  const takes = [shelf, new Counts()];
  for (const t of takes) {
    t.give({ n: 20, name: "slot" + 20 });
  }
  shelf.give({ n: 21, name: "shelf" + 21 });
  const sub = new Sub();
  console.log(sub.take({ n: 22, name: "sub" + 22 }));
  storeAny({ name: "stored" + 23 });
  storeLater({ name: "later" + 24 });
  console.log(storeSecond({ n: 25, name: "second" + 25 }));
  const back = handOn({ n: 26, name: "back" + 26 });
  let thrown = null;
  try {
    storeThrown({ name: "thrown" + 27 });
  } catch (e) {
    if (e instanceof Refused) {
      thrown = e.opt;
    }
  }
  over(6);
  console.log(shelf.held.map((p) => p.name).join(), sub.last?.name, anys[anys.length - 1].name);
  console.log(readers[0](), global .name, back?.name, thrown?.name);
  console.log(stores.length, second({ n: 1 }), hands({})?.n);

  // Not kept.
  let total = 0;
  for (let i = 0; i < 100; i++) {
    total += k.read({ n: i, name: "n" + i, at: { x: i }, go: () => i });
    total += reads({ n: i }, 3) + written({ n: i, name: "old" + i });
  }
  console.log("read", total, taken({ n: 1, name: "t" + 1 }), rest({ n: 1, name: "r" + 1 }));
  console.log(replaced({ name: "before" + 1 }));
  console.log(
    both({ name: "p" + 1, at: { x: 2 } }, await number(3), { name: "q" + 1 }) + (await number(4)),
  );
  const y = yields();
  console.log(y.next().value, y.next(over(2)).value, y.next(over(2)).value);
  console.log(yields().next().value);
  const cancelled = number(1).then((n) => both({ name: "c" + n }, n, {}));
  console.log(await cancelled);
  for (const n of [1, 2]) {
    try {
      console.log(refuses({ n, name: "x" + n, go: () => n }));
    } catch (e) {
      console.log((e).message);
    }
  }
}

main();
