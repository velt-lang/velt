// `k in r` on a record with a key typed `any` (#5441): converted as JavaScript converts a property
// key, once, after the record is evaluated.
const r = {
  a: 1,
  b: 2,
  "3": 3,
  "1.5": 4,
  null: 5,
  undefined: 6,
  true: 7,
  "1,2": 8,
  "[object Object]": 9,
  P1: 10,
  "10": 11,
  "0": 12,
  "1e+21": 13,
  NaN: 14,
};
const t = { name: "a", other: 4 };
const k = t.name;
console.log(k in r, t.other in r, "b" in r, !(k in r), !(t.other in r));

class P {
  x;
  constructor(x) {
    this.x = x;
  }
  toString() {
    return "P" + this.x;
  }
}

const yes = [
  "a",
  3,
  1.5,
  null,
  undefined,
  true,
  [1, 2],
  {},
  new P(1),
  BigInt(10),
  -0,
  1e21,
  NaN,
  "toString",
];
const no = ["z", 5, 2.5, false, [], [3, 4], new P(2), BigInt(11), Infinity, ""];
for (const v of yes) {
  console.log(v in r);
}
for (const v of no) {
  console.log(v in r);
}
const m = {};
m["x"] = "y";
const key = "x";
if (key in m) {
  console.log("has", m[key]);
}

function pick(name) {
  return name in m ? (m[name] ?? "") : "none";
}

console.log(pick("x"), pick("y"));

// The key, the record, then the key's conversion, once.
class Loud {
  toString() {
    console.log("convert");
    return "a";
  }
}

function theKey() {
  console.log("key");
  return new Loud();
}

function theRecord() {
  console.log("record");
  return r;
}

console.log(theKey() in theRecord());
let moving = "a";

function move() {
  moving = "zz";
  return r;
}

console.log(moving in move(), moving);
let live = { a: 1 };

class Swap {
  toString() {
    live = {};
    return "a";
  }
}

const swap = new Swap();
console.log(swap in live, Object.keys(live).length);
