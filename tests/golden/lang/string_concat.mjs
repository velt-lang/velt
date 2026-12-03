// The Node twin of tests/golden/lang/string_concat.velt (the same program without its types).
class Named {
  name        ;
  constructor(name        ) {
    this.name = name;
  }
  toString()         {
    return `<${this.name}>`;
  }
}

const a = "ab";
console.log(a.concat("cd"), a.concat("cd", "ef"), a);
console.log(`[${"".concat()}]`, `[${"".concat("")}]`, "".concat().length);
console.log(a.concat("cd", 1, true));
console.log(a.concat(1.5, -0, NaN, Infinity, null, undefined));
console.log("x".concat([1, 2], [[3, 4], 5], [], { k: 1 }));
console.log("num ".concat(1e21, " ", 255, " ", -1.25e-7));
console.log("named ".concat(new Named("n")));
const parts = ["p", "q"];
console.log("<".concat(...parts, ">"));
console.log("😀".concat("é").length, "é".concat("😀") === "é😀");
const long = "a long string that is not stored inline ".repeat(2);
let s = "";
for (let i = 0; i < 3; i++) {
  s = s.concat(long.slice(0, 5), String(i));
}
console.log(s, s.length);
