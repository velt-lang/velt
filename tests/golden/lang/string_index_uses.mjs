// Node twin of string_index_uses.velt.
const s = "abc";
const empty = s.slice(3);
function def(x = "default", n = 1) {
  return x + n;
}
const arrow = (x = "arrow") => x;
class Named {
  constructor(name = "unnamed") {
    this.name = name;
  }
  name;
  call(x = "method") {
    return this.name + x;
  }
  static make(x = "static") {
    return x;
  }
}
const past = s[9];
console.log(def(s[9]), def(s[1], 2), def(past), def(empty), arrow(s[9]), arrow(s[2]));
console.log(new Named(s[9]).call(s[9]), new Named(s[0]).call(s[1]), Named.make(s[9]));
let k = s[9];
k ??= "z";
let t = s[9];
t += "!";
let u = s[9];
u += s[1];
let o = s[9];
o ||= s[1];
o &&= s[9];
console.log(k, t, u, o === void 0, o ?? "none");
let v = s[9];
console.log(v);
v = "x";
console.log(v);
v = empty;
console.log(v === void 0, v === "");
for (let i2 = 1; i2 < 4; i2++) {
  let c = s[i2];
  c ??= "none";
  console.log(c);
  c += s[i2];
  console.log(c);
}
for (let c = s[9], i2 = 0; i2 < 2; i2++) {
  console.log(i2 === 1 ? c : "first");
  c = "later";
}
let changed = s[9];
const change = () => {
  changed = "closure";
};
change();
console.log(changed);
let w = s[0];
while (w !== void 0) {
  w = s[s.indexOf(w) + 1];
}
console.log(w);
console.log(
  `${s[9] && "x"} ${s[1] && "x"} [${s[9] && empty}] [${s[1] && empty}] [${empty && s[9]}]`
);
console.log(`[${empty || s[9]}] [${s[9] || empty}] [${s.length > 1 ? s[9] : empty}]`);
const o1 = s[9] && "x";
const o2 = s[1] && empty;
console.log(o1, o2 === "", (s[9] && empty) === void 0, (s[9] && empty) ?? "none");
const b = s.slice(1, 2);
console.log(s[9] === empty, empty === s[9], s[9] !== empty, empty !== past, past === empty);
console.log(s[1] === b, b === s[1], s[1] !== b, s[9] === s[8], s[9] === s[1], past === s[7]);
let calls = 0;
const next = () => {
  calls++;
  return "";
};
console.log(s[9] === next(), next() === s[9], calls, s[9] >= "", "" <= s[9]);
function read(i2) {
  switch (s[i2]) {
    case void 0:
      return "end";
    case "a":
      return "A";
    case "":
      return "empty";
    default:
      return "other " + s[i2];
  }
}
function against(i2, x) {
  const c = s[i2];
  switch (c) {
    case x:
      return "x";
    case "b":
      return "B" + c.length;
  }
  return "none";
}
function through(i2) {
  let n = 0;
  switch (s[i2]) {
    case "a":
      n++;
    case void 0:
      n++;
      break;
    default:
      n = 9;
  }
  return n;
}
console.log(read(0), read(1), read(9), read(-1));
console.log(against(9, empty), against(1, empty), against(0, "a"), against(2, empty));
console.log(through(0), through(1), through(9));
let i = 0;
const digits = "12";
while ("0123456789".includes(digits[i])) {
  i++;
}
console.log(i, "aeiou".includes(s[9]), "aeiou".includes(s[0]), "undefined!".includes(s[9]));
console.log("abc".indexOf(s[9]), "abc".indexOf(s[2]), "x".startsWith(s[9]), "x".endsWith(past));
console.log("q".replace("q", s[9]), "a-undefined".replace(s[9], "b"), "q".concat(s[9], s[0]));
console.log(
  "abc".indexOf(s[9], 1),
  "abc".lastIndexOf(s[9]),
  "abc".indexOf(s[0]),
  "bcd".indexOf(s[0])
);
console.log(
  "undefined".indexOf(s[9]),
  empty.includes(s[9]),
  "abc".indexOf(past),
  "aba".lastIndexOf(s[0])
);
class Reader {
  constructor(src) {
    this.src = src;
  }
  src;
  at = 0;
  kinds() {
    let out = "";
    for (this.at = 0; this.at <= this.src.length; this.at++) {
      out += `${"+-".indexOf(this.src[this.at])}${"+-".includes(this.src[this.at + 1])} `;
    }
    return out;
  }
  vowels() {
    let sum = 0;
    for (let i2 = 0; i2 < 9; i2++) {
      sum += "aeiou".indexOf(this.src[i2]);
    }
    return sum;
  }
}
const place = "abc".indexOf(s[1]);
console.log(new Reader("ae").vowels(), place);
console.log(new Reader("a+b-").kinds());
const parts = "a,,b".split(",");
console.log(
  ["", "a"].indexOf(s[9]),
  parts.includes(s[9]),
  parts.includes(""),
  parts.lastIndexOf(b)
);
const json = JSON.stringify(s[9]);
console.log(json, JSON.stringify(past), JSON.stringify(s[1]), typeof JSON.stringify(s[9]));
const middle = (n) => s[n / 2] ?? "none";
let half = 0.5;
console.log(s[1.5], s[NaN], s[1.5] === void 0, s[half] ?? "none", s[-1], s[-0], s[2 / 2]);
console.log(middle(1), middle(2), middle(3), middle(4), s[Math.floor(1.5)], s[s.length - 1]);
half += 0.5;
console.log(s[half], s[half * 2], s[half / 2] === "a", typeof s[half / 4], `${s[half / 2]}`);
