const size = (name, m) => {
  let nulls = 0;
  for (const v of m.values()) if (v === null) nulls++;
  console.log(name, m.size, nulls, m);
};
const returned = () => null;
size(
  "returned",
  new Map([
    ["x", returned()],
    [
      "y",
      {
        a: 1,
      },
    ],
  ]),
);
function nothing() {
  return null;
}
size(
  "generic",
  new Map([
    ["x", nothing()],
    [
      "y",
      {
        b: 1,
      },
    ],
  ]),
);
function put(m) {
  m.set("x", null);
}
const puts = new Map([
  [
    "y",
    {
      c: 1,
    },
  ],
]);
put(puts);
size("put", puts);
const chosen = new Map();
for (let i = 0; i < 4; i++)
  chosen.set(
    "k" + i,
    i % 2 === 0
      ? null
      : {
          d: i,
        },
  );
size("chosen", chosen);
size(
  "cast",
  new Map([
    ["x", null],
    [
      "y",
      {
        e: 1,
      },
    ],
  ]),
);
const loose = new Map([
  [
    "y",
    {
      f: 1,
    },
  ],
]);
loose.set("x", null);
size("any", loose);
const missing = new Map([
  [
    "y",
    {
      g: 1,
    },
  ],
]);
missing.set("x", undefined);
console.log("undefined", missing.size, [...missing.keys()], missing.has("x"));
class Base {
  h;
  constructor(h) {
    this.h = h;
  }
}
class Derived extends Base {}
const derived = null;
size(
  "derived",
  new Map([
    ["x", derived],
    ["y", new Derived(1)],
  ]),
);
const wide = null;
size(
  "wide",
  new Map([
    ["x", wide],
    [
      "y",
      {
        i: 1,
      },
    ],
  ]),
);
class Holder {
  held = null;
}
size(
  "field",
  new Map([
    ["x", new Holder().held],
    [
      "y",
      {
        k: 1,
      },
    ],
  ]),
);
const unnamed = null;
size(
  "constant",
  new Map([
    ["x", unnamed],
    [
      "y",
      {
        l: 1,
      },
    ],
  ]),
);
function convert(a) {
  return a;
}
size(
  "converted",
  new Map([
    ["x", convert(null)],
    [
      "y",
      {
        m: 1,
      },
    ],
  ]),
);
size(
  "other",
  new Map([
    ["x", derived],
    [
      "y",
      {
        o: 1,
      },
    ],
  ]),
);
const rows = [
  {
    k: "x",
    row: null,
  },
  {
    k: "y",
    row: {
      p: 1,
    },
  },
];
const read = new Map();
for (const r of rows) read.set(r.k, r.row);
size("row", read);
const big = null;
const two = {
  q: 2,
};
const small = new Map([
  ["x", big],
  ["y", two],
]);
for (const [k, v] of small) console.log(k, v == null, v === two);
size("small", small);
const smalls = new Set([big, two, big]);
console.log(smalls.size, smalls.has(big), smalls);
