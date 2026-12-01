// `Array<string>.join` in Velt (#2196): every result form (empty, one part, inline ASCII up to
// 23 bytes, heap ASCII, text that is not ASCII), separators longer than the parts, surrogate
// pairs split across a seam, and the joins that reach it (numbers, booleans, options, nested
// arrays, `any`).
function show(label, s) {
  console.log(`${label}: [${s}] ${s.length}`);
}

const none = [];
show("empty", none.join("-"));
show("one", ["only"].join("-"));
show("one empty", [""].join("-"));
show("two empty", ["", ""].join(""));
show("empties", ["", "", ""].join(","));
show("default sep", ["a", "b", "c"].join());
show("23 bytes", ["abcdefghij", "klmnopqrstu", ""].join("-"));
show("24 bytes", ["abcdefghij", "klmnopqrstuv", ""].join("-"));
show("16 bytes", ["abcdefg", "hijklmno"].join("|"));
show("long sep", ["a", "b", "c"].join("<-- a separator longer than any part -->"));
show("long sep short", ["", ""].join("0123456789012345678901"));
show("wide", ["é", "😀", "中文", "a"].join("—"));
show("wide sep", ["a", "b"].join("😀"));
show("wide long", ["résumé", "naïve café", "€100", "Ωmega"].join(" · "));
show("ascii then wide", ["plain ASCII text past the inline limit", "é"].join(""));

// Halves of a pair at a seam join into their character, as in JavaScript.
const hi = String.fromCharCode(0xd83d);
const lo = String.fromCharCode(0xde00);
const pair = [hi, lo].join("");
console.log(pair, pair.length, pair == "😀", pair.codePointAt(0));
const sepPair = ["a", "b"].join(hi + lo);
console.log(sepPair, sepPair.length);
const loneEnd = ["x", hi].join(",");
console.log(loneEnd.length, loneEnd + lo == "x,😀");
const seams = [hi, lo, hi, lo].join("");
console.log(seams, seams.length);
const sepHalf = [hi, hi].join(lo);
console.log(sepHalf.length, sepHalf == "😀" + hi);
const longPair = ["a long piece of ASCII text " + hi, lo + " and more after it"].join("");
console.log(longPair, longPair.length);

// A big join: a thousand pieces, then each as long as the inline limit and more.
const many = [];
for (let i = 0; i < 1000; i++) {
  many.push(`${i}`);
}
const big = many.join(",");
console.log(big.length, big.slice(0, 20), big.slice(big.length - 12));
const wideMany = [];
for (let i = 0; i < 1000; i++) {
  wideMany.push(i % 7 == 0 ? "é" + i : `${i}`);
}
const bigWide = wideMany.join("·");
console.log(bigWide.length, bigWide.slice(0, 12), bigWide.slice(bigWide.length - 9));
const huge = ["x".repeat(1 << 20), "y".repeat(1 << 20), "z"].join("-");
console.log(huge.length, huge.slice((1 << 20) - 2, (1 << 20) + 3));

// Joins of other element types go through the strings' join.
console.log([1, 2.5, -3].join(";"), [true, false, true].join(""));
const opt = ["a", null, "b"];
console.log(opt.join("-"));
const und = [1, undefined, 3];
console.log(und.join("-"));
const nested = [[1, 2], [3], []];
console.log(nested.join("|"), String(nested));
const mixed = ["s", 1, null, undefined, [2, [3, null]], true];
console.log(mixed.join("/"));
const held = ["p", "q", "r"];
console.log(held.join(), held.join("+"));
