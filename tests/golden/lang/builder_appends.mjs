// Node twin of builder_appends.velt: the same program with its types removed.

function pieces(n) {
  let out = "";
  for (let i = 0; i < n; i++) {
    out += String.fromCharCode(97 + (i % 26));
  }
  return out;
}

// Literal text of every length from 0 to 40 bytes after a short and a long head.
let lengths = "";
for (let n = 0; n <= 40; n++) {
  const lit = pieces(n);
  const short = `${n}:${lit}|`;
  const long = `${pieces(30)}${n}:${lit}|${true}`;
  lengths += `${short.length},${long.length};`;
}
console.log(lengths);

// Literal text inside templates, around the limits.
const k = 7;
const b = k > 3;
console.log(`k=${k} b=${b} not=${!b}`);
console.log(`12345678901234567890123${k}`);
console.log(`123456789012345678901234${k}${b}`);
console.log(`${k}12345678901234567890123456789012${!b}`);
console.log(`${k}123456789012345678901234567890123${b}`);
console.log(`ünïcödé ${k} 日本語のテキスト ${b} 😀 ${k}`);

// Halves of a surrogate pair joined across appends, in every order of the pieces.
const hi = String.fromCharCode(0xd83d);
const lo = String.fromCharCode(0xde00);
const joined = `${hi}${lo}`;
console.log(joined === "😀", joined.length, joined.codePointAt(0));
let grown = "x";
grown += hi;
grown += lo;
console.log(grown === "x😀", grown.length);
let long = pieces(40);
long += hi;
long += lo;
long += hi;
console.log(long.endsWith(`😀${hi}`), long.length);
const lone = `a${hi}b${lo}c`;
console.log(lone.length, JSON.stringify(lone));

// Empty appends and empty templates.
let empty = "";
empty += "";
empty += `${""}${""}`;
console.log(`[${empty}]`, empty.length, `${""}${""}x${""}`);

// A huge append, and many small ones.
const big = pieces(1 << 20);
const twice = `${big}${big}`;
console.log(twice.length, twice.slice((1 << 20) - 2, (1 << 20) + 2));
let many = "";
for (let i = 0; i < 100000; i++) {
  many += `${i % 10}`;
}
console.log(many.length, many.slice(0, 12), many.slice(99990));

// A builder appended to itself.
let self = "ab";
self += self;
self += `${self}-${self}`;
console.log(self, self.length);
let wide = "é😀";
wide += wide;
wide += `${wide}${wide}`;
console.log(wide, wide.length);

// JSON and console.log text built by generated code.
const o = {
  name: "Zoë \"Z\"",
  emoji: "😀",
  lone: hi,
  long: pieces(50),
  flags: [true, false, null],
  n: -0.5,
};
console.log(JSON.stringify(o));
console.log(JSON.stringify(o, null, 2));
console.log(o);
console.log([`${k}`, `${b}`, "é", hi + lo].join("|"));
console.log(String(b), String(!b), `${[1, 2, 3]}`);
