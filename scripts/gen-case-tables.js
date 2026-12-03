// Generates std/lang/string/case_upper_table.velt and case_lower_table.velt: the case mappings of
// `toUpperCase` and `toLowerCase` (std/lang/string/case_wide.velt) and the characters that decide
// a final sigma.
//
//   node scripts/gen-case-tables.js upper > std/lang/string/case_upper_table.velt
//   node scripts/gen-case-tables.js lower > std/lang/string/case_lower_table.velt
//   node scripts/gen-case-tables.js locale > std/lang/string/case_locale_table.velt
//
// (`locale`: the language-sensitive mappings of `toLocaleUpperCase` / `toLocaleLowerCase`,
// scripts/gen-locale-case-table.js.)
//
// Each mapping is what Node's own methods give, asked one code point at a time, and each kind
// what its `\p{Cased}` and `\p{Case_Ignorable}` match, so the tables are Node's by construction
// (SpecialCasing.txt's unconditional mappings included; its language-specific ones are not
// `toUpperCase`'s). It runs only on the Node, ICU and Unicode versions below, so a later run on
// another Node can't change the tables unnoticed.
const NODE_MAJOR = "22";
const ICU = "78.3";
const UNICODE = "17.0";

const v = process.versions;
const which = process.argv[2];
if (which !== "upper" && which !== "lower" && which !== "locale") {
  console.error("usage: node scripts/gen-case-tables.js upper|lower|locale");
  process.exit(2);
}
if (v.node.split(".")[0] !== NODE_MAJOR || v.icu !== ICU || v.unicode !== UNICODE) {
  console.error(
    `the tables are Node ${NODE_MAJOR}'s (ICU ${ICU}, Unicode ${UNICODE}); ` +
      `this is Node ${v.node} (ICU ${v.icu}, Unicode ${v.unicode})`,
  );
  process.exit(1);
}

if (which === "locale") {
  require("./gen-locale-case-table.js").main({ NODE_MAJOR, ICU, UNICODE });
  process.exit(0);
}

const upper = which === "upper";
const isSurrogate = (c) => c >= 0xd800 && c <= 0xdfff;

/** The mapping of each code point that has one, as code points. */
const maps = new Map();
for (let c = 0x80; c <= 0x10ffff; c++) {
  if (isSurrogate(c)) continue;
  const s = String.fromCodePoint(c);
  const m = upper ? s.toUpperCase() : s.toLowerCase();
  if (m !== s) maps.set(c, [...m].map((x) => x.codePointAt(0)));
}

// A table's byte is `FIRST` plus its value, all printable: no value is the backslash's.
const FIRST = 0x23;
const BACKSLASH = 0x5c - FIRST;
const VALUES = 0x7e - FIRST + 1;
/** The class of a code point whose mapping is in `SPECIAL`. */
const SPECIAL = 1;

/** The class of each delta: the ones used twice or more, then the lowest of the others. */
const uses = new Map();
for (const [c, to] of maps) {
  if (to.length === 1) {
    const d = to[0] - c;
    uses.set(d, (uses.get(d) ?? 0) + 1);
  }
}
const room = VALUES - 2 - 1; // without 0 (no mapping), `SPECIAL` and the backslash
const deltas = [
  ...[...uses].filter(([, n]) => n > 1).map(([d]) => d),
  ...[...uses].filter(([, n]) => n === 1).map(([d]) => d),
].slice(0, room);
const classOf = new Map();
const classDeltas = [0, 0];
for (const d of deltas) {
  if (classDeltas.length === BACKSLASH) classDeltas.push(0);
  classOf.set(d, classDeltas.length);
  classDeltas.push(d);
}

const special = [];
const classAt = (c) => {
  const to = maps.get(c);
  if (to === undefined) return 0;
  return (to.length === 1 ? classOf.get(to[0] - c) : undefined) ?? SPECIAL;
};
for (const [c, to] of maps) {
  if (classAt(c) === SPECIAL) special.push([c, to]);
}

// Two stages: the block of each page of 64 code points, then the blocks' classes.
const BITS = 6;
const end = ((Math.max(...maps.keys()) >> BITS) + 1) << BITS;
const numbers = new Map();
let pages = "";
let blocks = "";
const char = (n) => {
  if (n < 0 || n >= VALUES || n === BACKSLASH) throw new Error(`no byte for ${n}`);
  return String.fromCharCode(FIRST + n);
};
for (let page = 0; page < end >> BITS; page++) {
  let block = "";
  for (let i = 0; i < 1 << BITS; i++) block += char(classAt((page << BITS) + i));
  if (!numbers.has(block)) {
    if (numbers.size === BACKSLASH) {
      // The number no byte can hold: an empty block.
      numbers.set("", numbers.size);
      blocks += char(0).repeat(1 << BITS);
    }
    numbers.set(block, numbers.size);
    blocks += block;
  }
  pages += char(numbers.get(block));
}

const WIDTH = 92;
const text = (name, doc, s) => {
  const lines = [];
  for (let i = 0; i < s.length; i += WIDTH) lines.push(s.slice(i, i + WIDTH));
  return `/** ${doc} */\nexport const ${name}: string =\n  "${lines.join("\\\n")}";\n`;
};
/** `n` as `bytes` bytes of 7 bits each, the low ones first. */
const bytes7 = (n, bytes) => {
  let s = "";
  for (let i = 0; i < bytes; i++) s += String.fromCharCode((n >> (7 * i)) & 127);
  return s;
};
/** The text of a string of 7-bit values in a literal, cut into lines. */
const binary = (name, doc, s) => {
  const lines = [];
  let line = "";
  for (const ch of s) {
    const c = ch.charCodeAt(0);
    const plain = c >= 0x20 && c < 0x7f && ch !== '"' && ch !== "\\";
    const t = plain ? ch : `\\x${c.toString(16).padStart(2, "0")}`;
    if (line.length + t.length > WIDTH) {
      lines.push(line);
      line = "";
    }
    line += t;
  }
  lines.push(line);
  const head = `export const ${name}: string =`;
  // On one line when it fits, as `velt fmt` writes it.
  const short = lines.length === 1 && head.length + line.length + 4 <= 100;
  return `/** ${doc} */\n${head}${short ? " " : "\n  "}"${lines.join("\\\n")}";\n`;
};
const hex = (n) => `0x${n.toString(16)}`;

const P = upper ? "UPPER" : "LOWER";
const out = [
  `// velt/lang/string (internal): the mappings of \`to${upper ? "Upper" : "Lower"}Case\` for text that is not ASCII`,
  "// (std/lang/string/case_wide.velt), generated by scripts/gen-case-tables.js: do not edit.",
  "//",
  `// Unicode ${UNICODE}, as Node ${NODE_MAJOR} (ICU ${ICU}) maps. A byte of the two strings is ${hex(FIRST)} plus its value.`,
  "//",
  "// Derived from the Unicode Character Database, © Unicode, Inc., Unicode License v3",
  "// (https://www.unicode.org/license.txt).",
  "",
  "/** Code points from here on have no mapping. */",
  `export const ${P}_END: u32 = ${hex(end)};`,
  "",
  text(`${P}_PAGES`, "Per page of 64 code points, the number of its block.", pages),
  text(
    `${P}_BLOCKS`,
    `Per block, the classes of its 64 code points: 0 for no mapping, ${SPECIAL} for one in\n * \`${P}_SPECIAL\`.`,
    blocks,
  ),
  `/** Per class, what it adds to a code point. */\nexport const ${P}_DELTAS: i32[] = [\n` +
    classDeltas.map((d) => `  ${d},\n`).join("") +
    "];\n",
  `/** How many records \`${P}_SPECIAL\` holds. */\nexport const ${P}_SPECIALS: u64 = ${special.length};\n`,
  binary(
    `${P}_SPECIAL`,
    "The code points mapped to several, or by no class's delta, in order: the code point, then the\n * up to three it becomes (0 for none), 3 bytes of 7 bits each, the low bits first.",
    special
      .map(([c, to]) => {
        if (to.length > 3) throw new Error("more than three code points");
        return [c, ...to, 0, 0].slice(0, 4).map((x) => bytes7(x, 3)).join("");
      })
      .join(""),
  ),
];
if (!upper) {
  // Case_Ignorable wins: the rule skips such a character whatever its case.
  const kind = (c) => {
    const s = String.fromCodePoint(c);
    if (isSurrogate(c)) return 0;
    return /^\p{Case_Ignorable}$/u.test(s) ? 2 : /^\p{Cased}$/u.test(s) ? 1 : 0;
  };
  const runs = [];
  let last = -1;
  for (let c = 0; c <= 0x10ffff; c++) {
    const k = kind(c);
    if (k !== last) runs.push(bytes7(c * 4 + k, 4));
    last = k;
  }
  out.push(
    `/** How many runs \`CASE_KINDS\` holds. */\nexport const CASE_KIND_RUNS: u64 = ${runs.length};\n`,
    binary(
      "CASE_KINDS",
      "The kinds of all code points as runs, 4 bytes of 7 bits each, the low bits first: a run's first\n * code point times 4 plus its kind, which holds up to the next run's: 0 for neither, 1 for Cased,\n * 2 for Case_Ignorable (cased or not).",
      runs.join(""),
    ),
  );
}
process.stdout.write(out.join("\n"));
