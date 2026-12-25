// Node twin of string_index_assigned.velt.
const s = "ab";
function scan(text) {
  let out = "";
  let e = "start";
  for (let i = 0; ; i++) {
    e = text[i];
    if (e === void 0) {
      break;
    }
    out += e + ",";
  }
  return out + e;
}
function next(text) {
  let pos = 0;
  let ch;
  let out = "";
  do {
    ch = text[pos++];
    out += `[${ch}]`;
  } while (ch !== void 0);
  return out;
}
function whole(text) {
  let c2 = "";
  let i = 0;
  while ((c2 = text[i++]) !== void 0) {
    if (c2 === "b") {
      c2 = "";
    }
  }
  return i;
}
console.log(scan("xy"), next("xy"), whole("abc"));
let a = "";
a = s[9];
console.log(a, a === void 0, a === "", a ?? "none", typeof a);
a = "";
console.log(a === void 0, a === "", a ?? "none");
let b = "one";
if (a === "") {
  b = s[9];
  console.log(b);
}
b = "two";
console.log(b);
let c = "";
s.length > 5 && (c = s[9]);
console.log(c === "", c === void 0);
s.length > 1 && (c = s[9]) === void 0 && console.log("missing", c);
c = s[1];
c = s[2];
console.log(c, c === void 0);
c += "|";
console.log(c);
function rounds(text) {
  let last = "-";
  let out = "";
  for (let i = 0; i < 4; i++) {
    out += last;
    last = text[i];
    out += last;
    last = "";
  }
  return out + last + ".";
}
function kept(text) {
  let out = "";
  for (let i = 0; i < text.length; i++) {
    let c2 = text[i];
    c2 = text[i + 1];
    c2 += "|";
    out += c2;
  }
  return out;
}
console.log(rounds("ab"), kept("ab"));
function given(x, i) {
  x = s[i];
  switch (x) {
    case void 0:
      return "end";
    case "a":
      return "first";
  }
  return x;
}
console.log(given("q", 0), given("q", 1), given("q", 2));
let d = "";
try {
  d = s[5];
  console.log(d);
} finally {
  d = "after";
}
console.log(d);
let f = "";
const set = () => {
  f = "closure";
};
f = s[7];
set();
console.log(f);
const parts = ["a", "b"];
console.log(parts.join(s[9]), parts.join(s[0]), "a b".split(s[9]).length, "a b".split(s[1]));
