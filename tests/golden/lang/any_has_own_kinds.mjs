// Node twin of any_has_own_kinds.velt.
class P {
  x = 1;
  #p = 2;
  m() {
    return this.#p;
  }
  get g() {
    return 3;
  }
}
class Q extends P {
  y = 5;
}
const named = { a: 1, b: 2 };
const plain = { a: 1, toString: 2, "7": 1 };
const bare = Object.create(null);
bare["z"] = 1;
const hidden = { a: 1 };
Object.defineProperty(hidden, "x", {
  value: 2,
  enumerable: false,
  writable: true,
  configurable: true,
});
Object.defineProperty(hidden, "toString", {
  value: 3,
  enumerable: false,
  writable: true,
  configurable: true,
});
const absent = { a: 1, "3": 4 };
const source = { a: 1, "3": 2, more: 5, constructor: 6 };
const kept = source;
delete kept.more;
const parsed = JSON.parse('{"a":1,"n":null,"o":{"b":1}}');
const values = [
  ["class", new P()],
  ["subclass", new Q()],
  ["named", named],
  ["plain", plain],
  ["bare", bare],
  ["hidden", hidden],
  ["absent", absent],
  ["source", source],
  ["converted", source],
  ["deleted", kept],
  ["parsed", parsed],
  ["typed", parsed],
  ["view", parsed],
  ["array", [1, 2]],
  ["empty", []],
  ["tuple", [1, "a"]],
  ["string", "héy"],
  ["number", 5],
  ["map", new Map([["a", 1]])],
  ["error", new Error("m")],
  ["bytes", new Uint8Array(2)],
];
const keys = [
  "a",
  "b",
  "x",
  "y",
  "m",
  "g",
  "#p",
  "z",
  "n",
  "o",
  "more",
  "0",
  "1",
  "2",
  "3",
  "7",
].concat([
  "-0",
  "01",
  "1.0",
  "4294967295",
  "",
  "length",
  "toString",
  "constructor",
  "__proto__",
  "message",
]);
for (const [name, v] of values) {
  console.log(name, keys.filter((k) => Object.hasOwn(v, k)).join());
}
const any = named;
console.log("a" in any, "c" in any, "toString" in any);
