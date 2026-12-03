// `toLocaleUpperCase` and `toLocaleLowerCase` (std/lang/string/case_locale.velt, #4083): Turkish and
// Azeri dotted and dotless i both ways, with the dot above after `I` across marks of other classes
// and not across accents; Lithuanian dots kept under accents and dropped after soft-dotted
// letters; Greek uppercasing without accents (a diphthong broken by an accent, the disjunctive
// `ή`, iota subscripts); the default for other languages; the first tag of a list; Intl's aliases;
// tags with extensions; the RangeErrors of tags that aren't well-formed; and calls through `any`.
// The output is Node 22.23's (ICU 78.3, Unicode 17.0).

/** The UTF-16 code units of `s`, in hex. */
function hex(s) {
  let out = "";
  for (let i = 0; i < s.length; i++) {
    out += (i > 0 ? "." : "") + s.charCodeAt(i).toString(16);
  }
  return out;
}

function both(lang, s) {
  const u = s.toLocaleUpperCase(lang);
  const l = s.toLocaleLowerCase(lang);
  console.log(lang, hex(s), "upper", hex(u), "lower", hex(l));
}

function turkish() {
  for (const lang of ["tr", "az"]) {
    for (const s of [
      "title", "TITLE", "İstanbul", "ıi", "I\u0307", "I\u0316\u0307", "I\u0301\u0307",
      "\u0307I\u0307", "Iİ\u0307", "kAIÇ", "DİYARBAKIR", "a{b[c", "A[B{C", "ĨÌ",
    ]) {
      both(lang, s);
    }
  }
  console.log("TITLE".toLocaleLowerCase("tr"), "title".toLocaleUpperCase("az"));
  // A final sigma, with the language's own `I` before it.
  for (const lang of ["tr", "lt"]) {
    both(lang, "ΑΣ ΣΑΣ IΣ ΑΣ.");
  }
}

function lithuanian() {
  for (const s of [
    "I\u0301", "J\u0303", "\u012e\u0300", "I\u0316\u0301", "I\u0301\u0316", "IJ", "\u00cc\u00cd\u0128",
    "i\u0307", "i\u0307\u0301", "i\u0316\u0307", "j\u0307", "\u012f\u0307", "a\u0307", "i\u0301\u0307", "\u0128", "\u0128\u0300",
  ]) {
    both("lt", s);
  }
}

function greek() {
  for (const s of [
    "άλφα", "Άλφα", "ή", "ή ή", "αή", "ή α", "ή\u0300", "η\u0301", "άι", "άυ", "αϊ", "ΐ", "ΰ",
    "ᾳ", "ᾼ", "ᾷ", "ᾳ\u0345", "ἀ\u0345", "ἄλφα", "ὤ", "ϊ\u0301", "α\u0308\u0301", "ευ\u0301", "Ͱ\u0301",
    "ϐ\u0301", "ϒ\u0301", "Ω\u0301", "άλφα βήτα γάμμα",
    // A diphthong broken by an accent: the dialytika added takes the accent's form.
    "άι", "άυ", "Άϊ", "ᾶι", "α\u0301ι", "α\u0301υ", "α\u0301ϊ", "ά\u0308ι", "έι ήυ όι", "\u2126\u0301",
  ]) {
    both("el", s);
  }
}

function others() {
  for (const lang of ["en", "de", "und", "trtrtr"]) {
    both(lang, "İstanbul ΣΑΣ ßtraße");
    both(lang, "a{b[c A[B{C");
  }
  console.log("i".toLocaleUpperCase(), "I".toLocaleLowerCase(), "i".toLocaleUpperCase(undefined));
  console.log("first", "i".toLocaleUpperCase(["en", "tr"]), "i".toLocaleUpperCase(["tr", "!!"]),
    "i".toLocaleUpperCase([]));
  console.log("lists", hex("I\u00cc".toLocaleLowerCase(["tr"])), hex("I\u00cc".toLocaleLowerCase(["lt"])),
    hex("\u03ac\u0301\u03b9".toLocaleUpperCase(["el"])), hex("i\u0307".toLocaleUpperCase(["lt"])));
  for (const tag of [
    "TR", "tr-TR", "tur", "aze", "azj", "AZ-Latn-AZ", "az-Cyrl", "lit", "LT-lt", "gre", "ell",
    "tr-u-co-trad", "tr-x-private", "tr-1901", "tr-t-en", "en-t-tr", "tr-Latn-TR-u-nu-latn",
    "tr-u-co", "tr-u-attr-co-trad", "tr-u-1ab", "tr-t-en-latn-us-h0-hybrid", "tr-t-es-419", "tr-t-h0-abc-def", "tr-u-co-co-12", "tr-u-co-trad-co-z9", "tr-u-0a-0a-Latn-s0", "lit-u-co-co-s0", "en-co-u-co-az-az-z9", "tr-u-ca-ca-12-ab-abc", "tr-u-co-co-t-en", "tr-t-h0-abc-h0-def", "tr-x-a-x-b", "tr-1994-1994a",
  ]) {
    console.log(tag, "i".toLocaleUpperCase(tag), "I".toLocaleLowerCase(tag),
      "i\u0307".toLocaleUpperCase(tag), "ά".toLocaleUpperCase(tag));
  }
}

function errors() {
  for (const tag of [
    "", "tr_TR", "x-tr", "i-klingon", "root", "trtr", "-tr", "tr--tr", "tr-tr-tr", "en-gb-oed",
    "tr-\u00e4", "tr-", "tr-u", "tr-u-a", "tr-x", "ab-c", "TR-1901-1901", "tr-a-bc-a-de",
    "tr-x-abcdefghi", "tr-u-abc-defghijkl",
    "abcdefghi",
    // The grammar of the `u` and `t` extensions.
    "tr-u-a1", "lt-U-a1-phonebk", "tr-U-12-1234-12", "az-U-419-12", "tr-U-AZ-12-co-aa", "lt-1234-U-m0",
    "az-el-U-tur-a1", "tr-t-12", "tr-t-d0", "az-t-true-1901", "az-t-polyton-k0", "el-1994-t-1a",
    "el-t-latn-u-TR", "el-true-t-en-s0-tr", "en-t-h0-el-ca", "tr-u-co-co-a", "tr-u-abc-abc-z9", "tr-u-co-co-t-12", "tr-u-ca-ca-12-ab-12", "tr-t-en-1901-1901", "el-T-de-1abc-1abc", "tr-t-ca-en-1902-1902-1902", "tr-u-co-t-co-polyton-polyton", "abcdefgh-t-ca-ab-az-gregory", "tr-t-en-en-en-Latn", "qaa-9_a", "tr-9ab", "tr-12a", "tr-x-ı", "tr-u-co-ı", "en-x-é", "TR-X-é", "tr-x-\u0000b", "tr-ı",
  ]) {
    try {
      console.log("no error", "i".toLocaleUpperCase(tag));
    } catch (e) {
      console.log(JSON.stringify(tag), String(e));
    }
    try {
      console.log("no error", "I".toLocaleLowerCase([tag, "tr"]));
    } catch (e) {
      console.log(JSON.stringify(tag), "in a list", String(e));
    }
  }
}

function throughAny() {
  const x = "title İ";
  console.log(x.toLocaleUpperCase("tr"), x.toLocaleLowerCase("tr"), x.toLocaleUpperCase(["el"]));
  console.log(x.toLocaleUpperCase(), x.toLocaleLowerCase(5), x.toLocaleUpperCase(["az", "en"]));
}

function main() {
  turkish();
  lithuanian();
  greek();
  others();
  errors();
  throughAny();
}

main();
