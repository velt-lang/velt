// The `locale` table of scripts/gen-case-tables.js: std/lang/string/case_locale_table.velt, the
// language-sensitive case mappings of `toLocaleUpperCase` / `toLocaleLowerCase`
// (std/lang/string/case_locale.velt), as Node's own methods give them (ICU): SpecialCasing.txt's
// conditional mappings for Turkish, Azeri and Lithuanian, and ICU's Greek uppercasing.
//
// - What each language maps differently, one code point at a time: Node asked for every code
//   point (az must map as tr does). The contexts of SpecialCasing.txt (After_I, Before_Dot,
//   More_Above, After_Soft_Dotted) are code in case_locale.velt; what they read is here:
// - each code point's part in them: Soft_Dotted, and its canonical combining class, 230 (above)
//   or another that isn't 0, read off Node's own mappings in those contexts;
// - the language subtags Intl canonicalizes to one of the languages (`tur` to `tr`);
// - ICU's data of each Greek letter for its uppercasing (GreekUpper in ustrcase.cpp): its capital
//   without diacritics, and whether it is a vowel and has an accent, a dialytika or an iota
//   subscript, read off its NFD.

/** The languages with mappings of their own (V8's `StringLocaleConvertCase`). */
const LANGS = ["tr", "az", "lt", "el"];

const isSurrogate = (c) => c >= 0xd800 && c <= 0xdfff;
const cps = (s) => [...s].map((x) => x.codePointAt(0));

/**
 * 0 for a combining class of 0, 1 for 230 (above), 2 for any other, plus 4 for Soft_Dotted: read
 * off Node's own contexts, so as ICU reads them (a precomposed mark's class is its own, which its
 * NFD doesn't show: U+0F73 is 0). Lithuanian keeps the dot of a `j` before a mark of class 230
 * (More_Above); Turkish lowercases `I` to `i` before a dot past marks of other classes
 * (Before_Dot); Lithuanian drops a dot after a soft-dotted letter (After_Soft_Dotted).
 */
function markKind(c) {
  const x = String.fromCodePoint(c);
  let k = 0;
  if (("J" + x).toLocaleLowerCase("lt").startsWith("j\u0307")) k = 1;
  else if (("I" + x + "\u0307").toLocaleLowerCase("tr").startsWith("i")) k = 2;
  if ((x + "\u0307").toLocaleUpperCase("lt") === x.toLocaleUpperCase("lt")) k |= 4;
  return k;
}

// ICU's GreekUpper flags (ustrcase.cpp).
const HAS_VOWEL = 0x1000;
const HAS_YPOGEGRAMMENI = 0x2000;
const HAS_ACCENT = 0x4000;
const HAS_DIALYTIKA = 0x8000;
const HAS_OTHER_GREEK_DIACRITIC = 0x20000;
const VOWELS = new Set([0x391, 0x395, 0x397, 0x399, 0x39f, 0x3a5, 0x3a9]);

/** A precomposed diacritic's flag (ICU's `getDiacriticData`, the dialytika precomposed). */
function diacritic(m) {
  if ([0x300, 0x301, 0x342, 0x302, 0x303, 0x311].includes(m)) return HAS_ACCENT;
  if (m === 0x308) return HAS_DIALYTIKA;
  if (m === 0x344) return HAS_DIALYTIKA | HAS_ACCENT;
  if (m === 0x345) return HAS_YPOGEGRAMMENI;
  if ([0x304, 0x306, 0x313, 0x314, 0x343].includes(m)) return HAS_OTHER_GREEK_DIACRITIC;
  return -1;
}

/**
 * ICU's data of the Greek letter `c` (any letter of the Greek script in its ranges, `ϐ` and `Ͱ`
 * too): the capital of its NFD's first code point, a vowel's flag, and the flags of the marks
 * after it; or 0.
 */
function greekData(c) {
  const s = String.fromCodePoint(c);
  if (!/^\p{L}$/u.test(s)) return 0;
  const [base, ...marks] = cps(s.normalize("NFD"));
  if (!/^\p{Script=Greek}$/u.test(String.fromCodePoint(base))) return 0;
  const up = cps(String.fromCodePoint(base).toUpperCase());
  if (up.length !== 1 || up[0] >= 0x400) return 0;
  let data = up[0];
  if (VOWELS.has(data)) data |= HAS_VOWEL;
  for (const m of marks) {
    const d = diacritic(m);
    if (d > 0) data |= d;
  }
  return data;
}

exports.main = function main({ NODE_MAJOR, ICU, UNICODE }) {
  // What each language maps differently, one code point at a time.
  const differs = (lang, upper) => {
    const out = [];
    for (let c = 0; c <= 0x10ffff; c++) {
      if (isSurrogate(c)) continue;
      const s = String.fromCodePoint(c);
      const own = upper ? s.toLocaleUpperCase(lang) : s.toLocaleLowerCase(lang);
      const plain = upper ? s.toUpperCase() : s.toLowerCase();
      if (own !== plain) out.push([c, cps(own)]);
    }
    return out;
  };
  const maps = {};
  for (const lang of ["tr", "az", "lt"]) {
    for (const upper of [true, false]) maps[`${lang}${upper ? "U" : "L"}`] = differs(lang, upper);
  }
  for (const d of ["U", "L"]) {
    if (JSON.stringify(maps[`az${d}`]) !== JSON.stringify(maps[`tr${d}`])) {
      throw new Error("az maps differently from tr: case_locale.velt treats them as one");
    }
  }

  // Runs of the code points' parts in the contexts: the mark class, plus 4 for Soft_Dotted.
  const runs = [];
  let last = -1;
  for (let c = 0; c <= 0x10ffff; c++) {
    let k = 0;
    if (!isSurrogate(c)) {
      k = markKind(c);
    }
    if (k !== last) runs.push(c * 8 + k);
    last = k;
  }

  // The language subtags Intl canonicalizes to one of `LANGS`.
  const aliases = [];
  const L = "abcdefghijklmnopqrstuvwxyz";
  for (const a of L) {
    for (const b of L) {
      for (const tag of [a + b, ...[...L].map((c) => a + b + c)]) {
        if (LANGS.includes(tag)) continue;
        let to;
        try {
          to = Intl.getCanonicalLocales(tag)[0].split("-")[0];
        } catch {
          continue;
        }
        if (LANGS.includes(to)) {
          // locale_tag.velt reads a two-letter language as it is, without the aliases.
          if (tag.length === 2) throw new Error(`a two-letter alias: ${tag} is ${to}`);
          aliases.push(`${tag}-${to}`);
        }
      }
    }
  }

  // The Greek letters' data, in ICU's ranges.
  const greek = [];
  const ranges = [
    [0x370, 0x3ff],
    [0x1f00, 0x1fff],
    [0x2126, 0x2126],
  ];
  for (const [lo, hi] of ranges) {
    for (let c = lo; c <= hi; c++) {
      const d = greekData(c);
      if (d !== 0) greek.push([c, d]);
    }
  }

  const WIDTH = 92;
  const bytes7 = (n, bytes) => {
    let s = "";
    for (let i = 0; i < bytes; i++) s += String.fromCharCode(Math.floor(n / 128 ** i) % 128);
    return s;
  };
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
    const short = lines.length === 1 && head.length + line.length + 4 <= 100;
    return `/** ${doc} */\n${head}${short ? " " : "\n  "}"${lines.join("\\\n")}";\n`;
  };
  const count = (name, doc, n) => `/** ${doc} */\nexport const ${name}: u64 = ${n};\n`;
  const records = (list) =>
    list
      .map(([c, to]) => {
        if (to.length > 3) throw new Error("more than three code points");
        return [c, ...to, 0, 0].slice(0, 4).map((x) => bytes7(x, 3)).join("");
      })
      .join("");
  const RECORD =
    "in order: the code point, then the up to three it becomes (0 for none), 3 bytes of 7\n * bits each, the low bits first.";
  const mapping = (name, what, list) => [
    count(`${name}S`, `How many records \`${name}\` holds.`, list.length),
    binary(name, `${what}, ${RECORD}`, records(list)),
  ];

  const out = [
    "// velt/lang/string (internal): the language-sensitive case mappings of `toLocaleUpperCase` and",
    "// `toLocaleLowerCase` (std/lang/string/case_locale.velt), generated by",
    "// scripts/gen-case-tables.js (scripts/gen-locale-case-table.js): do not edit.",
    "//",
    `// Unicode ${UNICODE}, as Node ${NODE_MAJOR} (ICU ${ICU}) maps.`,
    "//",
    "// Derived from the Unicode Character Database, © Unicode, Inc., Unicode License v3",
    "// (https://www.unicode.org/license.txt).",
    "",
    ...mapping("TR_UPPER", "What `toLocaleUpperCase` maps differently in Turkish and Azeri", maps.trU),
    ...mapping("TR_LOWER", "What `toLocaleLowerCase` maps differently in Turkish and Azeri", maps.trL),
    ...mapping("LT_UPPER", "What `toLocaleUpperCase` maps differently in Lithuanian", maps.ltU),
    ...mapping("LT_LOWER", "What `toLocaleLowerCase` maps differently in Lithuanian", maps.ltL),
    count("MARK_RUNS", "How many runs `MARKS` holds.", runs.length),
    binary(
      "MARKS",
      "The code points' parts in the contexts as runs, 4 bytes of 7 bits each, the low bits first: a\n * run's first code point times 8 plus its kind, which holds up to the next run's: the combining\n * class (0 for 0, 1 for 230, 2 for any other), plus 4 for Soft_Dotted.",
      runs.map((r) => bytes7(r, 4)).join(""),
    ),
    `/** The language subtags Intl canonicalizes to one with mappings of its own, \`from-to\`. */\nexport const LANG_ALIASES: string = "${aliases.join(" ")}";\n`,
    count("GREEK_LETTERS", "How many records `GREEK` holds.", greek.length),
    binary(
      "GREEK",
      "ICU's data of the Greek letters for their uppercasing, in order: the code point, then its\n * capital without diacritics plus the flags (0x1000 a vowel, 0x2000 an iota subscript, 0x4000 an\n * accent, 0x8000 a dialytika), 3 bytes of 7 bits each, the low bits first.",
      greek.map(([c, d]) => bytes7(c, 3) + bytes7(d, 3)).join(""),
    ),
  ];
  process.stdout.write(out.join("\n"));
};
