// Node twin of record_spread_taken_defined.velt.
const SYM = Symbol("tag");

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

function bareSpread() {
  const bare = Object.create(null);
  bare.n = 1;
  return { ...bare };
}

function viewSpread(src) {
  const v = src;
  return { ...v };
}

function tagSpread() {
  const tagged = { s: 1 };
  tagged[SYM] = 7;
  return { ...tagged };
}

function main() {
  console.log(withAccessor());
  console.log(withHidden());

  const p = bareSpread();
  console.log("toString" in p, p.n);

  const o = { a: 1 };
  const v = viewSpread(o);
  v.b = 2;
  console.log(JSON.stringify(o), JSON.stringify(v));

  const t = tagSpread();
  console.log(t[SYM], JSON.stringify(t));

  let last = {};
  for (let i = 0; i < 1000; i++) {
    const { drop, ...kept } = { drop: i, v: i, w: i * 2 };
    last = { ...kept };
  }
  console.log(JSON.stringify(last));
}

main();
