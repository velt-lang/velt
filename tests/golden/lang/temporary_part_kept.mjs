// A value read two or more fields or tuple elements deep out of a temporary (what a call, a
// getter, a record's or `Map`'s element, `pop`, `find` or `await` gives) stays valid when the
// object it came from is replaced (#5517): it was freed with the temporary.

const list = (s) => [s + Math.floor(Math.random())];
const part = (s) => ({
  f: { list: list(s), pair: [list(s), { inner: list(s) }] },
  opt: { o: { p: list(s) } },
});

const store = { k: part("a") };
const map = new Map([["k", part("a")]]);
let nested = [[list("a"), 1], 1];
const tuple = () => nested;

class Holder {
  held = part("a");
  get current() {
    return this.held;
  }
}

const holder = new Holder();
let queue = [part("a")];

function reset(s) {
  store.k = part(s);
  map.set("k", part(s));
  nested = [[list(s), 1], 1];
  holder.held = part(s);
  queue = [part(s)];
}

// Each reads a part, replaces what it came from, then uses the part.
const reads = [
  ["record", () => store["k"].f.list],
  ["record, a tuple in it", () => store["k"].f.pair[0]],
  ["record, three deep", () => store["k"].f.pair[1].inner],
  ["record, an option", () => store["k"].opt.o.p],
  ["record, ?.", () => store["k"]?.opt?.o?.p ?? []],
  ["map", () => map.get("k").f.list],
  ["call, a tuple in a tuple", () => tuple()[0][0]],
  ["getter", () => holder.current.f.pair[1].inner],
  ["find", () => queue.find(() => true).f.list],
  ["pop", () => queue.pop().f.pair[0]],
  ["cast", () => (store["k"]).f.list],
  ["either", () => (Math.random() < 2 ? store["k"] : holder.held).f.list],
];
for (const [name, read] of reads) {
  const got = read();
  reset("z");
  console.log(name, got);
  reset("a");
}

function locals() {
  const kept = store["k"].f.list;
  const both = [store["k"].f.list, store["k"].f.pair[0]];
  const object = { v: map.get("k").f.pair[1].inner };
  const {
    f: {
      pair: [first, { inner }],
    },
  } = store["k"];
  let assigned = [];
  assigned = tuple()[0][0];
  const text = () => kept.join();
  reset("z");
  console.log(kept, both, object, first, inner, assigned, text());
  reset("a");
}
locals();

async function waits() {
  const load = async () => store["k"];
  const inner = (await load()).f.pair[1].inner;
  const pair = store["k"].f.pair;
  await null;
  reset("z");
  await null;
  console.log("await", inner, pair);
}
waits();
