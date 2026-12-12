// Node twin of json_stringify_throws_stops.velt.
let ran2 = 0;
let seen = 0;

class Late {
  toJSON() {
    ran2++;
    return 1;
  }
}

function fails() {
  throw new Error("first");
}

const list = [new Late()];
const two = {
  get a() {
    return fails();
  },
  b: new Late(),
  get c() {
    ran2++;
    return 2;
  },
  d: list,
};
try {
  console.log(JSON.stringify(two));
} catch (e) {
  console.log(String(e), ran2, seen);
}

// the replacer isn't called for the members after the one that threw
class Throws {
  toJSON() {
    return fails();
  }
}

const many = { a: 1, t: new Throws(), b: 2, c: [3, 4], l: new Late() };
try {
  console.log(
    JSON.stringify(many, (k, v) => {
      seen++;
      return v;
    }),
);
} catch (e) {
  console.log(String(e), ran2, seen);
}
seen = 0;
const manyAny = { a: 1, t: two, b: 2, c: list };
try {
  console.log(
    JSON.stringify(manyAny, (k, v) => {
      seen++;
      return v;
    }),
);
} catch (e) {
  console.log(String(e), ran2, seen);
}
seen = 0;
const self = {
  a: 1,
  get t() {
    return fails();
  },
  b: list,
};
try {
  console.log(
    JSON.stringify(self, function (           k, v) {
      seen++;
      return v;
    }),
);
} catch (e) {
  console.log(String(e), ran2, seen);
}
seen = 0;
const within = { a: 1, t: self, n: [1, 2] };
try {
  console.log(
    JSON.stringify(
      within,
      (k, v) => {
        seen++;
        return v;
      },
      2,
),
);
} catch (e) {
  console.log(String(e), ran2, seen);
}
seen = 0;
// a replacer declared with `JsonValue`, over a value held as `any`
const manyJson = { a: 1, t: new Throws(), b: 2, c: list };
try {
  console.log(
    JSON.stringify(manyJson, (k, v) => {
      seen++;
      return v;
    }),
  );
} catch (e) {
  console.log(String(e), ran2, seen);
}
