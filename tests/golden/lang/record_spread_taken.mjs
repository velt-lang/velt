// Node twin of record_spread_taken.velt.
const SYM = Symbol("tag");

function split(props) {
  const { children, key, ...rest } = props;
  return { ...rest };
}

function keepBoth(props) {
  const { key, ...rest } = props;
  const copy = { ...rest };
  copy.added = true;
  rest.other = 1;
  return [rest, copy];
}

const seen = new WeakMap();
const kept = new WeakSet();

function weakly(props) {
  const { a, ...rest } = props;
  seen.set(rest, 1);
  kept.add(rest);
  const w = new WeakRef(rest);
  const c = { ...rest };
  c.z = 5;
  const d = w.deref();
  return [seen.has(c), kept.has(c), d !== undefined && d.z === 5];
}

function withAccessor() {
  let reads = 0;
  const acc = { a: 1 };
  Object.defineProperty(acc, "g", {
    get() {
      reads++;
      return 7;
    },
    enumerable: false,
    configurable: true,
  });
  const c = { ...acc };
  return `${reads} ${"g" in c} ${Object.keys(c)} ${JSON.stringify(c)}`;
}

function withHidden() {
  const hid = { a: 1 };
  Object.defineProperty(hid, "h", { value: 5, enumerable: false, writable: true, configurable: true });
  const c = { ...hid };
  return `${"h" in c} ${Object.keys(c)} ${JSON.stringify(c)}`;
}

class Holder {
  r = { a: 1, b: 2 };
}

function main() {
  const made = split({ a: 1, children: [1, 2], key: "k", b: "two", 3: "three", 1: "one" });
  console.log(Object.keys(made), JSON.stringify(made));

  const [rest, copy] = keepBoth({ key: "k", x: 1 });
  console.log(JSON.stringify(rest), JSON.stringify(copy));

  const base = { p: 1 };
  const alias = base;
  const spread = { ...base };
  spread.p = 2;
  console.log(base.p, alias.p, spread.p);

  const h = new Holder();
  const fromField = { ...h.r };
  fromField.a = 10;
  console.log(h.r.a, fromField.a);

  const bare = Object.create(null);
  bare.n = 1;
  const proto = { ...bare };
  console.log("toString" in bare, "toString" in proto, proto.n);

  const tagged = { s: 1 };
  tagged[SYM] = 7;
  const tagCopy = { ...tagged };
  console.log(tagCopy[SYM], tagged[SYM]);

  let last = {};
  for (let i = 0; i < 1000; i++) {
    const { drop, ...kept } = { drop: i, v: i, w: i * 2 };
    last = { ...kept };
  }
  console.log(JSON.stringify(last));

  console.log(weakly({ a: 1, b: 2 }));

  const captured = { c: 1 };
  const read = () => captured.c;
  const out = { ...captured };
  out.c = 9;
  console.log(read(), out.c);

  console.log(withAccessor());
  console.log(withHidden());
}

main();
