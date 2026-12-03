// `toUpperCase` and `toLowerCase` of text that is not ASCII (std/lang/string/case_wide.velt, #2196):
// every character that becomes several (SpecialCasing.txt), the final sigma in its contexts,
// title-case letters, Georgian, Cherokee, the letters beyond the BMP, lone surrogates, lengths
// around the blocks of ASCII and the inline strings, text that grows, and a sum over every code
// point. The output is Node 22.23's (Unicode 17.0).

/** The UTF-16 code units of `s`, in hex. */
function hex(s) {
  let out = "";
  for (let i = 0; i < s.length; i++) {
    out += (i > 0 ? "." : "") + s.charCodeAt(i).toString(16);
  }
  return out;
}

function show(label, s) {
  console.log(label, s.toUpperCase(), s.toLowerCase(), hex(s.toUpperCase()), hex(s.toLowerCase()));
}

// The characters whose upper case is several characters, and `İ`, whose lower case is.
const SPECIAL = [
  [0xdf, 0xdf],
  [0x130, 0x130],
  [0x149, 0x149],
  [0x1f0, 0x1f0],
  [0x390, 0x390],
  [0x3b0, 0x3b0],
  [0x587, 0x587],
  [0x1e96, 0x1e9a],
  [0x1e9e, 0x1e9e],
  [0x1f50, 0x1f50],
  [0x1f52, 0x1f52],
  [0x1f54, 0x1f54],
  [0x1f56, 0x1f56],
  [0x1f80, 0x1faf],
  [0x1fb2, 0x1fb4],
  [0x1fb6, 0x1fb7],
  [0x1fbc, 0x1fbc],
  [0x1fc2, 0x1fc4],
  [0x1fc6, 0x1fc7],
  [0x1fcc, 0x1fcc],
  [0x1fd2, 0x1fd3],
  [0x1fd6, 0x1fd7],
  [0x1fe2, 0x1fe4],
  [0x1fe6, 0x1fe7],
  [0x1ff2, 0x1ff4],
  [0x1ff6, 0x1ff7],
  [0x1ffc, 0x1ffc],
  [0xfb00, 0xfb06],
  [0xfb13, 0xfb17],
];

function special() {
  let all = "";
  for (const r of SPECIAL) {
    for (let c = r[0]; c <= r[1]; c++) {
      const s = String.fromCodePoint(c);
      all += s;
      console.log(c.toString(16), hex(s.toUpperCase()), hex(s.toLowerCase()));
    }
  }
  console.log(all.length, all.toUpperCase().length, all.toLowerCase().length, all.toUpperCase());
}

function sigma() {
  const contexts = [
    "Σ",
    "ΣΣ",
    "ΣΣΣ",
    "AΣ",
    "ΣA",
    "AΣA",
    "ΑΣ ΟΔΟΣ",
    "ὈΔΥΣΣΕΎΣ",
    "aΣ.",
    "aΣ.b",
    "aΣ'b",
    "aΣ'",
    "'Σ",
    "a'Σ",
    "a.'^`:Σ",
    "a Σ",
    "aΣ b",
    "1Σ",
    "aΣ1",
    "a1Σ",
    "aΣ́",
    "áΣ",
    "aΣ́b",
    "a­Σ",
    "aΣ­",
    "aΣ­b",
    "ʰΣ",
    "aʰΣ",
    "aΣʰ",
    "ǅΣ",
    "Σǅ",
    "aΣ\u{1f600}",
    "\u{1f600}Σ",
    "a\u{e0001}Σ",
    "aΣ\u{e0001}b",
    "\u{10400}Σ",
    "aΣ\u{10400}",
    "日Σ",
    "aΣ日",
    "ªΣ",
    "aΣª",
    "aΣ’b",
    "Σ’",
    "aΣ_b",
    "aΣ-b",
    "ΑΣΑΣ ΑΣ,ΑΣ;ΑΣ",
  ];
  for (const s of contexts) {
    console.log(hex(s), s.toLowerCase(), hex(s.toLowerCase()), s.toUpperCase().length);
  }
  let long = "Α";
  for (let i = 0; i < 40; i++) {
    long += "'";
  }
  console.log((long + "Σ").toLowerCase().endsWith("ς"), (long + "Σ" + long).toLowerCase());
}

function lone() {
  const hi = String.fromCharCode(0xd83d);
  const lo = String.fromCharCode(0xde00);
  for (const s of [
    "a" + hi + "ßL" + lo,
    "ΑΣ" + hi + "Σ",
    hi,
    lo,
    lo + hi,
    "é" + hi,
    hi + "é" + lo,
    "ΑΣ" + lo,
    "Σ" + hi + "ΑΣ",
    String.fromCharCode(0xd801) + "Σ",
    "ä".repeat(12) + lo,
  ]) {
    const u = s.toUpperCase();
    const l = s.toLowerCase();
    console.log(hex(u), hex(l), u.length, l.length, (u + lo).length);
  }
}

function lengths() {
  // Text that is not ASCII before, between and after runs of ASCII of every length.
  let run = "";
  let sum = 0;
  for (let n = 0; n < 40; n++) {
    const s = run + "é" + run + "Ж" + run;
    const u = s.toUpperCase();
    const l = s.toLowerCase();
    sum += u.length + l.length;
    if (n % 5 === 0) {
      console.log(n, u, l);
    }
    run += "aZ09@[`{ mixedCASE-_~\x7f\x00!".charAt(n % 23);
  }
  console.log(sum);
  // Every character three times as long.
  console.log("ΐ".repeat(50).toUpperCase().length, "ΐ".repeat(50).toUpperCase().slice(-6));
  console.log(
    "ŉ".repeat(33).toUpperCase(),
    "Ⱥ".repeat(33).toLowerCase(),
    "İ".repeat(20).toLowerCase().length,
  );
  const kept = "日本語テキスト".repeat(3);
  console.log(kept.toUpperCase() === kept, kept.toLowerCase() === kept, kept.toUpperCase());
}

function everyCodePoint() {
  let up = 0;
  let low = 0;
  let changed = 0;
  for (let c = 0; c < 0x20000; c++) {
    const s = String.fromCodePoint(c);
    const u = s.toUpperCase();
    const l = s.toLowerCase();
    if (u !== s || l !== s) {
      changed++;
    }
    for (let i = 0; i < u.length; i++) {
      up = (up * 31 + u.charCodeAt(i)) % 1000000007;
    }
    for (let i = 0; i < l.length; i++) {
      low = (low * 31 + l.charCodeAt(i)) % 1000000007;
    }
  }
  console.log(changed, up, low);
}

function main() {
  show("title", "ǄǅǆǇǈǉǊǋǌǱǲǳ");
  show("georgian", "აბგ ᲐᲑᲒ ჰჱჲ Ⴀⴀ");
  show("cherokee", "ᎠᎡᎢ Ᏸᏸ ꭰꭱꭲ");
  show("cyrillic", "Привет, МИР! ёЁ ѐЀ ҊҋӀӏ");
  show("greek", "Ά ά Έ ό ύ ώ ς σ ϐ ϑ ϕ ϖ ϰ ϱ ϵ ϴ Ͱͱ ͺ ᾼ ῼ");
  show("armenian", "Ճշմարտություն և");
  show("latin", "Straße ÀÉÎõ ÿŸ ıI iİ ſ K Å µ Œœ ẞ Ɐɐ ꞪꞮ Ꟁꟁ");
  show("others", "Ⰰⰰ Ⲁⲁ Ꙁꙁ ⅷⅧ ⓐⒶ ａＡ");
  show(
    "beyond",
    "\u{10400}\u{10428} \u{104b0}\u{104d8} \u{10c80}\u{10cc0} \u{118a0}\u{118c0} \u{16e40}\u{16e60} \u{1e900}\u{1e922} \u{1f600}",
  );
  special();
  sigma();
  lone();
  lengths();
  everyCodePoint();
}

main();
