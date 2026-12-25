// `k in r` with an `any` key in a program with symbols (#5441): a symbol, or an object whose
// `[Symbol.toPrimitive]` gives one, is looked up as the symbol.
const tag = Symbol("tag");
const other = Symbol("other");
const r = { a: 1, "3": 2, "Symbol(other)": 4, s: 1 };
r[tag] = 3;

class Named {
  [Symbol.toPrimitive](hint) {
    console.log("hint", hint);
    return "s";
  }
}

class Tagged {
  [Symbol.toPrimitive](hint) {
    return tag;
  }
}

const keys = [
  "a",
  3,
  tag,
  other,
  Symbol.iterator,
  null,
  true,
  [3],
  {},
  new Named(),
  new Tagged(),
  "toString",
  "zz",
];
for (const k of keys) {
  console.log(k in r, !(k in r));
}
const bare = Object.create(null);
bare.a = 1;
for (const k of ["a", "toString", tag]) {
  console.log(k in bare);
}
